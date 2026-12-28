use crate::gateway::application::initiated::deletion;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use super::super::sessions::{cleanup, erasing, identity, mutations};
use super::{AppApplication, AppProjectSummary, rows};
use crate::gateway::GatewayApplicationError;
use crate::gateway::application::AppAssetCommand;
use crate::gateway::application::storage::AppStorageCode;
use crate::gateway::application::{app_error, events, storage::AppStorageError};
use butler_core::public_text::trim_js_whitespace;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct AppProjectUpdate {
    pub display_name: Option<String>,
    pub pinned: Option<bool>,
    pub archived: Option<bool>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AppProjectActionResult {
    pub project: AppProjectSummary,
    /// Browser owners to close after this committed mutation; never part of the wire response.
    #[serde(skip)]
    pub(crate) deleted_sessions: Vec<String>,
}

impl AppApplication {
    pub(crate) async fn update_project_owned(
        &self,
        project_id: String,
        input: AppProjectUpdate,
    ) -> Result<AppProjectActionResult, GatewayApplicationError> {
        if input.archived == Some(true) {
            return self
                .project_lifecycle(
                    project_id,
                    ProjectLifecycle::Archive,
                    input.display_name,
                    input.pinned,
                )
                .await;
        }
        let clock = self.dependencies.identity_clock.clone();
        let subscribers = self.subscribers.clone();
        let (result, restored) = self
            .storage
            .execute(move |db| {
                update_project(db, &subscribers, &project_id, &input, clock.as_ref())
            })
            .await
            .map_err(app_error)?;
        for session in restored {
            cleanup::complete_logged(self, session).await;
        }
        Ok(result)
    }

    pub(crate) async fn archive_project_owned(
        &self,
        project_id: String,
    ) -> Result<AppProjectActionResult, GatewayApplicationError> {
        self.project_lifecycle(project_id, ProjectLifecycle::Archive, None, None)
            .await
    }

    pub(crate) async fn pin_project_owned(
        &self,
        project_id: String,
        pinned: Option<bool>,
    ) -> Result<AppProjectActionResult, GatewayApplicationError> {
        let current_id = project_id.clone();
        let current = self
            .storage
            .execute(move |db| rows::active_by_id(db, &current_id))
            .await
            .map_err(app_error)?
            .ok_or_else(|| public(404, "project_not_found", "Project not found."))?;
        let input = AppProjectUpdate {
            display_name: None,
            pinned: Some(pinned.unwrap_or(!current.pinned)),
            archived: None,
        };
        self.update_project_owned(project_id, input).await
    }

    pub(crate) async fn delete_project_owned(
        &self,
        project_id: String,
        permanent: bool,
    ) -> Result<AppProjectActionResult, GatewayApplicationError> {
        self.project_lifecycle(
            project_id,
            if permanent {
                ProjectLifecycle::PermanentDelete
            } else {
                ProjectLifecycle::Delete
            },
            None,
            None,
        )
        .await
    }

    async fn project_lifecycle(
        &self,
        project_id: String,
        action: ProjectLifecycle,
        display_name: Option<String>,
        pinned: Option<bool>,
    ) -> Result<AppProjectActionResult, GatewayApplicationError> {
        let query_id = project_id.clone();
        let sessions = self
            .storage
            .execute(move |db| project_session_ids(db, &query_id))
            .await
            .map_err(app_error)?;
        if action == ProjectLifecycle::PermanentDelete {
            cleanup::replay(self).await;
        }
        for session_id in sessions.clone() {
            self.stop_session_work(&session_id, action != ProjectLifecycle::PermanentDelete)
                .await;
        }
        let app = self.clone_handle();
        self.deletion_tasks
            .run(async move {
                app.commit_project_lifecycle(project_id, action, display_name, pinned, sessions)
                    .await
            })
            .await
    }

    /// The change of the project and what follows its commit.
    async fn commit_project_lifecycle(
        self,
        project_id: String,
        action: ProjectLifecycle,
        display_name: Option<String>,
        pinned: Option<bool>,
        sessions: Vec<String>,
    ) -> Result<AppProjectActionResult, GatewayApplicationError> {
        let clock = self.dependencies.identity_clock.clone();
        let subscribers = self.subscribers.clone();
        let (mut result, deleted_sessions) = self
            .storage
            .execute(move |db| {
                let change = |db: &mut Connection| {
                    lifecycle_project(
                        db,
                        &subscribers,
                        &project_id,
                        action,
                        display_name.as_deref(),
                        pinned,
                        clock.as_ref(),
                    )
                };
                if action == ProjectLifecycle::PermanentDelete {
                    erasing(db, change)
                } else {
                    change(db)
                }
            })
            .await
            .map_err(app_error)?;
        if action == ProjectLifecycle::PermanentDelete {
            cleanup::hand_to_purge(&self, deleted_sessions).await;
        } else {
            for session_id in &sessions {
                cleanup::complete_logged(&self, session_id.clone()).await;
            }
            // Archived sessions close their owners too.
            result.deleted_sessions = sessions;
        }
        if action != ProjectLifecycle::Archive
            && let Err(error) = self.assets_owned(AppAssetCommand::Sweep).await
        {
            tracing::warn!(?error, "Assets of a deleted project were not swept");
        }
        Ok(result)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ProjectLifecycle {
    Archive,
    Delete,
    PermanentDelete,
}

fn project_session_ids(db: &Connection, project_id: &str) -> Result<Vec<String>, AppStorageError> {
    let mut statement = db
        .prepare(
            "SELECT c.id FROM chats c JOIN projects p ON p.id=c.project_id WHERE c.project_id=? ORDER BY c.created_at ASC,c.rowid ASC",
        )
        .map_err(AppStorageError::sqlite)?;
    statement
        .query_map([project_id], |row| row.get(0))
        .map_err(AppStorageError::sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(AppStorageError::sqlite)
}

fn update_project(
    db: &mut Connection,
    subscribers: &crate::gateway::application::events::EventSubscribers,
    project_id: &str,
    input: &AppProjectUpdate,
    clock: &dyn crate::gateway::application::AppIdentityClock,
) -> Result<(AppProjectActionResult, Vec<String>), AppStorageError> {
    let tx = db.savepoint().map_err(AppStorageError::sqlite)?;
    let row = rows::any_by_id(&tx, project_id)?.ok_or_else(|| {
        AppStorageError::new(AppStorageCode::ProjectNotFound, "Project not found.")
    })?;
    let display_name = input
        .display_name
        .as_deref()
        .map(trim_js_whitespace)
        .filter(|value| !value.is_empty())
        .unwrap_or(&row.display_name);
    let pinned = input.pinned.unwrap_or(row.pinned);
    let archived = input.archived.unwrap_or(row.archived);
    let status = match input.archived {
        Some(true) => "archived",
        Some(false) => "active",
        None => row.status.as_str(),
    };
    tx.execute(
        "UPDATE projects SET display_name=?1,pinned=?2,archived=?3,status=?4,updated_at=?5 WHERE id=?6",
        params![display_name,i64::from(pinned),i64::from(archived),status,clock.now_iso(),project_id],
    )
    .map_err(AppStorageError::sqlite)?;
    let restored = if input.archived == Some(false) {
        restore_chats(&tx, project_id, clock)?
    } else {
        Vec::new()
    };
    let project = read_project(&tx, project_id)?;
    let event = append_project_event(&tx, "project.updated", &project, clock)?;
    tx.commit().map_err(AppStorageError::sqlite)?;
    let mut session_ids = Vec::with_capacity(restored.len());
    for (id, session_event) in restored {
        events::publish(subscribers, &session_event);
        session_ids.push(id);
    }
    // Append order: live clients drop an event older than the last one they saw.
    events::publish(subscribers, &event);
    Ok((
        AppProjectActionResult {
            project,
            deleted_sessions: Vec::new(),
        },
        session_ids,
    ))
}

/// Un-archives the chats this project's archiving archived, each as if on its own:
/// work that outlived the archive must not become usable again, and open owners hear of it.
fn restore_chats(
    db: &Connection,
    project_id: &str,
    clock: &dyn crate::gateway::application::AppIdentityClock,
) -> Result<Vec<(String, crate::gateway::AppEventEnvelope)>, AppStorageError> {
    let mut statement = db
        .prepare(
            "SELECT id FROM chats WHERE project_id=? AND archived_by_project=1 ORDER BY created_at ASC,rowid ASC",
        )
        .map_err(AppStorageError::sqlite)?;
    let ids = statement
        .query_map([project_id], |row| row.get::<_, String>(0))
        .map_err(AppStorageError::sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(AppStorageError::sqlite)?;
    let mut restored = Vec::with_capacity(ids.len());
    for id in ids {
        let hint = identity::runtime_hint(db, &id)?;
        cleanup::record_archive(db, &id, &hint)?;
        db.execute(
            "UPDATE chats SET archived=0,archived_by_project=0 WHERE id=?",
            [&id],
        )
        .map_err(AppStorageError::sqlite)?;
        let (_, event) = mutations::append_updated(db, &id, clock)?;
        restored.push((id, event));
    }
    Ok(restored)
}

fn lifecycle_project(
    db: &mut Connection,
    subscribers: &crate::gateway::application::events::EventSubscribers,
    project_id: &str,
    action: ProjectLifecycle,
    display_name: Option<&str>,
    pinned: Option<bool>,
    clock: &dyn crate::gateway::application::AppIdentityClock,
) -> Result<(AppProjectActionResult, Vec<String>), AppStorageError> {
    let tx = db.savepoint().map_err(AppStorageError::sqlite)?;
    let row = rows::any_by_id(&tx, project_id)?.ok_or_else(|| {
        AppStorageError::new(AppStorageCode::ProjectNotFound, "Project not found.")
    })?;
    if action == ProjectLifecycle::PermanentDelete {
        return delete_project_chats(tx, subscribers, rows::summary(row, None), clock);
    }
    let display_name = display_name
        .map(trim_js_whitespace)
        .filter(|name| !name.is_empty())
        .unwrap_or(&row.display_name);
    let pinned = pinned.unwrap_or(row.pinned);
    tx.execute(
        "UPDATE projects SET display_name=?1,pinned=?2,archived=1,status='archived',updated_at=?3 WHERE id=?4",
        params![display_name,i64::from(pinned),clock.now_iso(),project_id],
    )
    .map_err(AppStorageError::sqlite)?;
    let project = read_project(&tx, project_id)?;
    let updated_event = append_project_event(&tx, "project.updated", &project, clock)?;
    record_archives(&tx, project_id)?;
    tx.execute(
        "UPDATE chats SET archived_by_project=CASE WHEN archived=0 THEN 1 ELSE archived_by_project END,archived=1,updated_at=?1 WHERE project_id=?2",
        params![clock.now_iso(), project_id],
    )
    .map_err(AppStorageError::sqlite)?;
    let deleted_event = if action == ProjectLifecycle::Delete {
        Some(append_project_event(
            &tx,
            "project.deleted",
            &project,
            clock,
        )?)
    } else {
        None
    };
    tx.commit().map_err(AppStorageError::sqlite)?;
    events::publish(subscribers, &updated_event);
    if let Some(event) = deleted_event {
        events::publish(subscribers, &event);
    }
    Ok((
        AppProjectActionResult {
            project,
            deleted_sessions: Vec::new(),
        },
        Vec::new(),
    ))
}

fn record_archives(db: &Connection, project_id: &str) -> Result<(), AppStorageError> {
    for session in project_session_ids(db, project_id)? {
        let hint = identity::runtime_hint(db, &session)?;
        cleanup::record_archive(db, &session, &hint)?;
    }
    Ok(())
}

fn delete_project_chats(
    tx: rusqlite::Savepoint<'_>,
    subscribers: &events::EventSubscribers,
    project: AppProjectSummary,
    clock: &dyn crate::gateway::application::AppIdentityClock,
) -> Result<(AppProjectActionResult, Vec<String>), AppStorageError> {
    let sessions = project_session_ids(&tx, &project.id)?;
    for session in &sessions {
        let hint = identity::runtime_hint(&tx, session)?;
        cleanup::record_delete(&tx, session, &hint)?;
        deletion::delete_chat(&tx, session, &clock.now_iso())?;
        tx.execute(
            "INSERT INTO app_canon_session_deletes(op_id,session_hint) VALUES(?1,?2)",
            params![format!("session-delete:{session}"), hint],
        )
        .map_err(AppStorageError::sqlite)?;
    }
    for session in &sessions {
        // Before the chat row: the monitor refresh would drop its summary later.
        tx.execute("DELETE FROM app_work_monitor WHERE chat_id=?1", [session])
            .map_err(AppStorageError::sqlite)?;
    }
    tx.execute("DELETE FROM chats WHERE project_id=?", [&project.id])
        .map_err(AppStorageError::sqlite)?;
    // The draft trigger releases their files.
    tx.execute(
        "DELETE FROM app_canon_drafts WHERE project_id=?",
        [&project.id],
    )
    .map_err(AppStorageError::sqlite)?;
    tx.execute("DELETE FROM projects WHERE id=?", [&project.id])
        .map_err(AppStorageError::sqlite)?;
    let mut session_events = Vec::with_capacity(sessions.len());
    for id in &sessions {
        session_events.push(events::append_unpublished(
            &tx,
            "session.permanently_deleted",
            None,
            butler_core::json::json_object!({"session": {"id": id}}),
            &clock.now_iso(),
        )?);
    }
    let event = append_project_event(&tx, "project.permanently_deleted", &project, clock)?;
    tx.commit().map_err(AppStorageError::sqlite)?;
    for session_event in &session_events {
        events::publish(subscribers, session_event);
    }
    events::publish(subscribers, &event);
    Ok((
        AppProjectActionResult {
            project,
            deleted_sessions: sessions.clone(),
        },
        sessions,
    ))
}

fn read_project(db: &Connection, id: &str) -> Result<AppProjectSummary, AppStorageError> {
    rows::any_by_id(db, id)?
        .map(|row| rows::summary(row, None))
        .ok_or_else(|| AppStorageError::new(AppStorageCode::ProjectNotFound, "Project not found."))
}

fn append_project_event(
    db: &Connection,
    event_type: &str,
    project: &AppProjectSummary,
    clock: &dyn crate::gateway::application::AppIdentityClock,
) -> Result<crate::gateway::AppEventEnvelope, AppStorageError> {
    events::append_unpublished(
        db,
        event_type,
        None,
        butler_core::json::json_object!({"project":project}),
        &clock.now_iso(),
    )
}

fn public(status: u16, code: &str, message: &str) -> GatewayApplicationError {
    GatewayApplicationError::Public {
        status,
        code: code.to_owned(),
        message: message.to_owned(),
        source: None,
    }
}
