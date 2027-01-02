use crate::gateway::application::initiated::deletion;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use super::{cleanup, read};
use crate::gateway::GatewayApplicationError;
use crate::gateway::application::keyed_locks::KeyedGuard;
use crate::gateway::application::storage::AppStorageCode;
use crate::gateway::application::{AppApplication, app_error, events, storage::AppStorageError};
use butler_core::public_text::trim_js_whitespace;
use butler_platform::sqlite::secure_delete;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct AppSessionUpdate {
    pub title: Option<String>,
    pub archived: Option<bool>,
    /// The conversation tool gave the title, so the one it replaced is kept.
    #[serde(skip)]
    pub title_by_tool: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct AppSessionActionResult {
    pub session: super::AppSessionSummary,
}

impl AppApplication {
    pub(crate) async fn update_session_owned(
        &self,
        session_id: String,
        input: AppSessionUpdate,
    ) -> Result<AppSessionActionResult, GatewayApplicationError> {
        let title = input
            .title
            .as_deref()
            .map(trim_js_whitespace)
            .map(str::to_owned);
        if input.title.is_some() && title.as_deref().is_none_or(str::is_empty) {
            return Err(public(
                400,
                "session_title_required",
                "Session title is required.",
            ));
        }
        if input.archived == Some(true) {
            return self.archive_session_owned(session_id, title).await;
        }
        // A chat that is already gone answers at once, not after its purge.
        self.read_session_row(session_id.clone()).await?;
        let cleanup_guard = self.session_cleanup_locks.acquire(session_id.clone()).await;
        self.read_session_row(session_id.clone()).await?;
        let clock = self.dependencies.identity_clock.clone();
        let subscribers = self.subscribers.clone();
        let session = session_id.clone();
        let result = self
            .storage
            .execute(move |db| {
                mutate_session(
                    db,
                    &subscribers,
                    &session,
                    title,
                    input.title_by_tool,
                    input.archived,
                    clock.as_ref(),
                )
            })
            .await
            .map_err(app_error)?;
        if input.archived == Some(false) {
            cleanup::complete_locked_logged(self, session_id, &cleanup_guard).await;
        }
        Ok(result)
    }

    pub(crate) async fn archive_session_owned(
        &self,
        session_id: String,
        title: Option<String>,
    ) -> Result<AppSessionActionResult, GatewayApplicationError> {
        cleanup::replay(self).await;
        // A chat that is already gone answers at once, not after its purge.
        self.read_session_row(session_id.clone()).await?;
        let cleanup_guard = self.session_cleanup_locks.acquire(session_id.clone()).await;
        self.read_session_row(session_id.clone()).await?;
        if session_id == "general" {
            return Err(public(
                409,
                "general_channel_protected",
                "일반 채널은 보관하거나 삭제할 수 없습니다.",
            ));
        }
        let title = title.as_deref().map(trim_js_whitespace).map(str::to_owned);
        if title.as_deref().is_some_and(str::is_empty) {
            return Err(public(
                400,
                "session_title_required",
                "Session title is required.",
            ));
        }
        self.stop_session_work(&session_id, true).await;
        let clock = self.dependencies.identity_clock.clone();
        let subscribers = self.subscribers.clone();
        let session = session_id.clone();
        let result = self
            .storage
            .execute(move |db| {
                mutate_session(
                    db,
                    &subscribers,
                    &session,
                    title,
                    false,
                    Some(true),
                    clock.as_ref(),
                )
            })
            .await
            .map_err(app_error)?;
        cleanup::complete_locked_logged(self, session_id, &cleanup_guard).await;
        Ok(result)
    }

    pub(crate) async fn delete_session_owned(
        &self,
        session_id: String,
        permanent: bool,
    ) -> Result<AppSessionActionResult, GatewayApplicationError> {
        if !permanent {
            let result = self.archive_session_owned(session_id, None).await?;
            if let Err(error) = self
                .assets_owned(super::super::AppAssetCommand::Sweep)
                .await
            {
                tracing::warn!(?error, "Assets of an archived conversation were not swept");
            }
            return Ok(result);
        }
        cleanup::replay(self).await;
        // A chat that is already gone answers at once, not after its purge.
        self.read_session_row(session_id.clone()).await?;
        let cleanup_guard = self.session_cleanup_locks.acquire(session_id.clone()).await;
        self.read_session_row(session_id.clone()).await?;
        if session_id == "general" {
            return Err(public(
                409,
                "general_channel_protected",
                "일반 채널은 보관하거나 삭제할 수 없습니다.",
            ));
        }
        self.stop_session_work(&session_id, false).await;
        let app = self.clone_handle();
        self.deletion_tasks
            .run(async move { app.commit_deletion(session_id, cleanup_guard).await })
            .await
    }

    /// The deletion and what follows its commit.
    pub(in crate::gateway::application) async fn commit_deletion(
        self,
        session_id: String,
        cleanup_guard: KeyedGuard,
    ) -> Result<AppSessionActionResult, GatewayApplicationError> {
        let clock = self.dependencies.identity_clock.clone();
        let subscribers = self.subscribers.clone();
        let session = session_id.clone();
        let result = self
            .storage
            .execute(move |db| delete_permanently(db, &subscribers, &session_id, clock.as_ref()))
            .await
            .map_err(app_error)?;
        self.deletion_accepted(std::slice::from_ref(&session));
        // The deletion is committed: what is left to clean up never fails it.
        let canon = async {
            #[cfg(feature = "e2e-fixtures")]
            super::super::canon::hold(&self, "canon_session_delete").await?;
            super::super::canon_queue::complete_delete(&self, format!("session-delete:{session}"))
                .await
        }
        .await;
        if let Err(error) = canon {
            cleanup::log_left(&session, &error);
        }
        cleanup::complete_locked_logged(&self, session, &cleanup_guard).await;
        Ok(result)
    }

    async fn read_session_row(
        &self,
        session_id: String,
    ) -> Result<super::AppSessionSummary, GatewayApplicationError> {
        self.storage
            .execute(move |db| read::session(db, &session_id))
            .await
            .map_err(app_error)
    }
}

fn mutate_session(
    db: &mut Connection,
    subscribers: &crate::gateway::application::events::EventSubscribers,
    session_id: &str,
    title: Option<String>,
    title_by_tool: bool,
    archived: Option<bool>,
    clock: &dyn crate::gateway::application::AppIdentityClock,
) -> Result<AppSessionActionResult, AppStorageError> {
    let tx = db.savepoint().map_err(AppStorageError::sqlite)?;
    let current = read::session(&tx, session_id)?;
    if session_id == "general" && archived == Some(true) {
        return Err(AppStorageError::new(
            AppStorageCode::GeneralChannelProtected,
            "일반 채널은 보관하거나 삭제할 수 없습니다.",
        ));
    }
    // NULL leaves the kept title alone: no title was given.
    let keep_previous = title.as_ref().map(|_| title_by_tool);
    // Work that outlived the archive may have raised an approval since; it must
    // not become usable in the reopened chat.
    if archived == Some(true) || (archived == Some(false) && current.archived) {
        cleanup::record_archive(&tx, session_id, &current.session_hint)?;
    }
    let title = title.unwrap_or(current.title);
    let by_itself = archived.is_some();
    let archived = archived.unwrap_or(current.archived);
    let now = clock.now_iso();
    tx.execute(
        "UPDATE chats SET title=?1,archived=?2,updated_at=?3,\
         title_before_tool=CASE WHEN ?5 IS NULL THEN title_before_tool \
         WHEN ?5 THEN COALESCE(title_before_tool,title) END,\
         archived_by_project=CASE WHEN ?6 THEN 0 ELSE archived_by_project END WHERE id=?4",
        params![
            title,
            i32::from(archived),
            now,
            session_id,
            keep_previous,
            by_itself
        ],
    )
    .map_err(AppStorageError::sqlite)?;
    finish_update(tx, subscribers, session_id, clock)
}

fn delete_permanently(
    db: &mut Connection,
    subscribers: &crate::gateway::application::events::EventSubscribers,
    session_id: &str,
    clock: &dyn crate::gateway::application::AppIdentityClock,
) -> Result<AppSessionActionResult, AppStorageError> {
    erasing(db, |db| delete_chat(db, subscribers, session_id, clock))
}

/// Runs a permanent deletion so that the removed text does not stay readable.
pub(in crate::gateway::application) fn erasing<T>(
    db: &mut Connection,
    work: impl FnOnce(&mut Connection) -> Result<T, AppStorageError>,
) -> Result<T, AppStorageError> {
    secure_delete(db, AppStorageError::sqlite, work)
}

fn delete_chat(
    db: &mut Connection,
    subscribers: &crate::gateway::application::events::EventSubscribers,
    session_id: &str,
    clock: &dyn crate::gateway::application::AppIdentityClock,
) -> Result<AppSessionActionResult, AppStorageError> {
    let tx = db.savepoint().map_err(AppStorageError::sqlite)?;
    let session = read::session(&tx, session_id)?;
    if session_id == "general" {
        return Err(AppStorageError::new(
            AppStorageCode::GeneralChannelProtected,
            "일반 채널은 보관하거나 삭제할 수 없습니다.",
        ));
    }
    cleanup::record_delete(&tx, session_id, &session.session_hint)?;
    deletion::delete_chat(&tx, session_id, &clock.now_iso())?;
    // Before the chat row: the monitor refresh would drop its summary later.
    tx.execute(
        "DELETE FROM app_work_monitor WHERE chat_id=?1",
        [session_id],
    )
    .map_err(AppStorageError::sqlite)?;
    tx.execute(
        "INSERT INTO app_canon_session_deletes(op_id,session_hint) VALUES(?1,?2)",
        params![format!("session-delete:{session_id}"), session.session_hint],
    )
    .map_err(AppStorageError::sqlite)?;
    tx.execute("DELETE FROM chats WHERE id=?", [session_id])
        .map_err(AppStorageError::sqlite)?;
    let event = events::append_unpublished(
        &tx,
        "session.permanently_deleted",
        None,
        // The event log keeps no title or preview of a deleted chat.
        butler_core::json::json_object!({"session": {"id": session.id}}),
        &clock.now_iso(),
    )?;
    tx.commit().map_err(AppStorageError::sqlite)?;
    events::publish(subscribers, &event);
    Ok(AppSessionActionResult { session })
}

fn public(status: u16, code: &str, message: &str) -> GatewayApplicationError {
    GatewayApplicationError::Public {
        status,
        code: code.to_owned(),
        message: message.to_owned(),
        source: None,
    }
}

pub(in crate::gateway::application) fn compare_and_set_title(
    db: &mut Connection,
    subscribers: &events::EventSubscribers,
    id: &str,
    expected: &str,
    title: &str,
    clock: &dyn crate::gateway::application::AppIdentityClock,
) -> Result<(), AppStorageError> {
    if title == expected {
        return Ok(());
    }
    let tx = db.savepoint().map_err(AppStorageError::sqlite)?;
    let changed = tx
        .execute(
            "UPDATE chats SET title=?1,updated_at=?2 WHERE id=?3 AND title=?4",
            params![title, clock.now_iso(), id, expected],
        )
        .map_err(AppStorageError::sqlite)?;
    if changed == 0 {
        tx.commit().map_err(AppStorageError::sqlite)?;
        return Ok(());
    }
    finish_update(tx, subscribers, id, clock).map(|_| ())
}

fn finish_update(
    tx: rusqlite::Savepoint<'_>,
    subscribers: &events::EventSubscribers,
    session_id: &str,
    clock: &dyn crate::gateway::application::AppIdentityClock,
) -> Result<AppSessionActionResult, AppStorageError> {
    let (session, event) = append_updated(&tx, session_id, clock)?;
    tx.commit().map_err(AppStorageError::sqlite)?;
    events::publish(subscribers, &event);
    Ok(AppSessionActionResult { session })
}

pub(in crate::gateway::application) fn append_updated(
    db: &Connection,
    session_id: &str,
    clock: &dyn crate::gateway::application::AppIdentityClock,
) -> Result<(super::AppSessionSummary, crate::gateway::AppEventEnvelope), AppStorageError> {
    let session = read::session(db, session_id)?;
    let event = events::append_unpublished(
        db,
        "session.updated",
        None,
        butler_core::json::json_object!({"session":session}),
        &clock.now_iso(),
    )?;
    Ok((session, event))
}
