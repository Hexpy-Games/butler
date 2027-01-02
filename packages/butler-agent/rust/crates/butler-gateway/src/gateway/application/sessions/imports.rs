mod store;

use butler_turn::conversation::OutsideTurn;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

use super::super::{AppApplication, AppStorageError, app_error, sessions};
use crate::gateway::{GatewayApplicationError, GatewaySessionImports, app_session_hint};

pub(in crate::gateway) struct BeginSessionImport {
    pub(in crate::gateway) agent: String,
    pub(in crate::gateway) run_id: String,
    pub(in crate::gateway) source_session_id: String,
    pub(in crate::gateway) title: Option<String>,
    pub(in crate::gateway) project_id: Option<String>,
    pub(in crate::gateway) created_at: String,
    pub(in crate::gateway) updated_at: String,
}

struct AppendSessionImport {
    chat_id: String,
    turns: Vec<OutsideTurn>,
}

pub(in crate::gateway) struct FinishSessionImport {
    pub(in crate::gateway) chat_id: String,
    pub(in crate::gateway) summary: Option<String>,
}

pub(in crate::gateway) enum RemoveSessionImport {
    Removed,
    Continued,
    Gone,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(in crate::gateway) struct ImportResult {
    pub imported: usize,
    pub already_there: usize,
    pub unreadable: usize,
    pub without_project: usize,
    pub skipped_with_project: usize,
    pub new_projects: usize,
    pub hooks: usize,
    pub permission_rules: usize,
    pub stopped: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(in crate::gateway) enum SessionImportResult {
    Import(ImportResult),
    Undo {
        removed: usize,
        kept: usize,
        new_projects: usize,
    },
}

impl GatewaySessionImports for AppApplication {
    fn session_import_application(&self) -> Option<AppApplication> {
        Some(self.clone_handle())
    }
}

impl AppApplication {
    pub(in crate::gateway) async fn begin_session_import(
        &self,
        input: BeginSessionImport,
    ) -> Result<String, GatewayApplicationError> {
        let clock = self.dependencies.identity_clock.clone();
        let subscribers = self.subscribers.clone();
        self.storage
            .execute(move |db| store::begin(db, input, clock.as_ref(), &subscribers))
            .await
            .map_err(app_error)
    }

    pub(in crate::gateway) async fn append_session_import(
        &self,
        chat_id: String,
        turns: Vec<OutsideTurn>,
        stop: &CancellationToken,
    ) -> Result<(Result<bool, GatewayApplicationError>, Duration), GatewayApplicationError> {
        let _guard = self.session_cleanup_locks.acquire(chat_id.clone()).await;
        if stop.is_cancelled() {
            return Ok((Ok(false), Duration::ZERO));
        }
        let started = Instant::now();
        let input = AppendSessionImport {
            chat_id: chat_id.clone(),
            turns: turns.clone(),
        };
        let appended = self
            .storage
            .execute(move |db| store::append(db, input))
            .await
            .map_err(app_error)?;
        if !appended {
            return Ok((Ok(false), started.elapsed()));
        }
        let written = self
            .dependencies
            .conversation_imports
            .write(app_session_hint(&chat_id), turns)
            .await;
        Ok((written.map(|()| true), started.elapsed()))
    }

    pub(in crate::gateway) async fn finish_session_import(
        &self,
        input: FinishSessionImport,
        stop: &CancellationToken,
    ) -> Result<(bool, Duration), GatewayApplicationError> {
        let _guard = self
            .session_cleanup_locks
            .acquire(input.chat_id.clone())
            .await;
        if stop.is_cancelled() {
            return Ok((false, Duration::ZERO));
        }
        let started = Instant::now();
        let clock = self.dependencies.identity_clock.clone();
        let subscribers = self.subscribers.clone();
        let finished = self
            .storage
            .execute(move |db| store::finish(db, &input, clock.as_ref(), &subscribers))
            .await
            .map_err(app_error)?;
        Ok((finished, started.elapsed()))
    }

    pub(in crate::gateway) async fn remove_session_import(
        &self,
        chat_id: String,
        shutdown: &CancellationToken,
        pause: bool,
    ) -> Result<RemoveSessionImport, GatewayApplicationError> {
        let cleanup_guard = self.session_cleanup_locks.acquire(chat_id.clone()).await;
        if shutdown.is_cancelled() {
            return Ok(RemoveSessionImport::Gone);
        }
        let id = chat_id.clone();
        match self
            .storage
            .execute(move |db| store::mark_pending(db, &id))
            .await
            .map_err(app_error)?
        {
            Some(true) => {}
            Some(false) => return Ok(RemoveSessionImport::Continued),
            None => return Ok(RemoveSessionImport::Gone),
        }
        loop {
            if shutdown.is_cancelled() {
                return Ok(RemoveSessionImport::Gone);
            }
            let started = Instant::now();
            let id = chat_id.clone();
            let removed = self
                .storage
                .execute(move |db| sessions::erasing(db, |db| store::erase_batch(db, &id)))
                .await
                .map_err(app_error)?;
            if removed == 0 {
                break;
            }
            if pause {
                tokio::select! {
                    () = shutdown.cancelled() => return Ok(RemoveSessionImport::Gone),
                    () = tokio::time::sleep(started.elapsed() * 3) => {}
                }
            }
        }
        if shutdown.is_cancelled() {
            return Ok(RemoveSessionImport::Gone);
        }
        let app = self.clone_handle();
        let started = Instant::now();
        match self
            .deletion_tasks
            .run(async move { app.commit_deletion(chat_id, cleanup_guard).await })
            .await
        {
            Ok(_) => {}
            Err(GatewayApplicationError::Public { code, .. }) if code == "session_not_found" => {
                return Ok(RemoveSessionImport::Gone);
            }
            Err(error) => return Err(error),
        }
        if pause {
            tokio::select! {
                () = shutdown.cancelled() => return Ok(RemoveSessionImport::Gone),
                () = tokio::time::sleep(started.elapsed() * 3) => {}
            }
        }
        Ok(RemoveSessionImport::Removed)
    }

    pub(super) async fn recover_session_imports(&self) -> Result<(), GatewayApplicationError> {
        let pending = self
            .storage
            .read(|db| {
                let mut stmt = db
                    .prepare("SELECT chat_id FROM app_agent_session_imports WHERE state='pending'")
                    .map_err(AppStorageError::sqlite)?;
                stmt.query_map([], |row| row.get::<_, String>(0))
                    .map_err(AppStorageError::sqlite)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(AppStorageError::sqlite)
            })
            .await
            .map_err(app_error)?;
        let mut removal_failed = false;
        for chat_id in pending {
            if let Err(error) = self
                .remove_session_import(chat_id, &self.dependencies.service_shutdown, false)
                .await
            {
                tracing::warn!(%error, "Session import removal failed");
                removal_failed = true;
            }
        }
        if removal_failed || self.dependencies.service_shutdown.is_cancelled() {
            return Ok(());
        }
        let now = self.dependencies.identity_clock.now_iso();
        self.storage
            .execute(move |db| store::close_interrupted_runs(db, &now))
            .await
            .map_err(app_error)
    }

    pub(in crate::gateway) async fn start_session_import_run(
        &self,
        agent: String,
        run_id: String,
    ) -> Result<(), GatewayApplicationError> {
        let now = self.dependencies.identity_clock.now_iso();
        self.storage
            .execute(move |db| {
                db.execute(
                    "INSERT INTO app_agent_import_runs(agent,run_id,started_at) VALUES(?1,?2,?3)
                     ON CONFLICT(agent) DO UPDATE SET run_id=excluded.run_id,
                     started_at=excluded.started_at,result_json=NULL,finished_at=NULL",
                    params![agent, run_id, now],
                )
                .map(|_| ())
                .map_err(AppStorageError::sqlite)
            })
            .await
            .map_err(app_error)
    }

    pub(in crate::gateway) async fn save_session_import_result(
        &self,
        run_id: String,
        result: &SessionImportResult,
        finished: bool,
    ) -> Result<(), GatewayApplicationError> {
        let result =
            serde_json::to_string(result).map_err(GatewayApplicationError::internal_from)?;
        let now = finished.then(|| self.dependencies.identity_clock.now_iso());
        self.storage
            .execute(move |db| {
                db.execute(
                    "UPDATE app_agent_import_runs SET result_json=?2,finished_at=?3 WHERE run_id=?1",
                    params![run_id, result, now],
                ).map(|_| ()).map_err(AppStorageError::sqlite)
            })
            .await
            .map_err(app_error)
    }

    pub(in crate::gateway) async fn latest_session_import_run(
        &self,
        agent: String,
    ) -> Result<Option<(String, Option<SessionImportResult>, bool)>, GatewayApplicationError> {
        let row = self
            .storage
            .read(move |db| {
                db.query_row(
                    "SELECT r.run_id,r.result_json,EXISTS(SELECT 1 FROM app_agent_session_imports i
                        WHERE i.agent=r.agent AND i.run_id=r.run_id)
                     FROM app_agent_import_runs r WHERE r.agent=?1",
                    [agent],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, Option<String>>(1)?,
                            row.get::<_, bool>(2)?,
                        ))
                    },
                )
                .optional()
                .map_err(AppStorageError::sqlite)
            })
            .await
            .map_err(app_error)?;
        row.map(|(id, result, undoable)| {
            let result = result
                .as_deref()
                .map(serde_json::from_str)
                .transpose()
                .map_err(GatewayApplicationError::internal_from)?;
            let undoable = undoable && !matches!(result, Some(SessionImportResult::Undo { .. }));
            Ok((id, result, undoable))
        })
        .transpose()
    }

    pub(in crate::gateway) async fn session_import_chats(
        &self,
        agent: String,
        run_id: String,
    ) -> Result<Vec<String>, GatewayApplicationError> {
        self.storage
            .read(move |db| {
                let mut stmt = db.prepare(
                    "SELECT i.chat_id FROM app_agent_session_imports i JOIN chats c ON c.id=i.chat_id
                     WHERE i.agent=?1 AND i.run_id=?2 ORDER BY i.imported_at,c.rowid"
                ).map_err(AppStorageError::sqlite)?;
                stmt.query_map(params![agent, run_id], |row| row.get(0))
                    .map_err(AppStorageError::sqlite)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(AppStorageError::sqlite)
            })
            .await
            .map_err(app_error)
    }

    pub(in crate::gateway) async fn known_session_import_ids(
        &self,
        agent: String,
    ) -> Result<Vec<String>, GatewayApplicationError> {
        self.storage
            .read(move |db| {
                let mut stmt = db.prepare(
                    "SELECT source_session_id FROM app_agent_session_imports WHERE agent=?1 AND state='ready'",
                ).map_err(AppStorageError::sqlite)?;
                stmt.query_map([agent], |row| row.get(0))
                    .map_err(AppStorageError::sqlite)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(AppStorageError::sqlite)
            })
            .await
            .map_err(app_error)
    }
}
