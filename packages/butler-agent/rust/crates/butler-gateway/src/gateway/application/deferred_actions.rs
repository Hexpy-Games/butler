//! Archive, delete and stop of the replying conversation run once its reply is
//! delivered; a reply that did not finish drops them.

use std::time::Duration;

use rusqlite::{Connection, params};

use super::{
    AppApplication, AppStorageError, GatewayApplicationError, app_error, queue, queue_dispatcher,
};

const RETRY_AFTER: Duration = Duration::from_secs(5);

struct Deferred {
    chat_id: String,
    turn_id: String,
    action: String,
    /// `None` when the turn is gone.
    state: Option<String>,
}

/// Settles once, then whenever a turn ends.
pub(super) fn start(application: &AppApplication) {
    let app = application.clone_handle();
    tokio::spawn(async move {
        loop {
            let failed = app.settle_deferred_actions().await;
            tokio::select! {
                () = app.dependencies.service_shutdown.cancelled() => return,
                () = app.deferred_wake.notified() => {}
                () = tokio::time::sleep(RETRY_AFTER), if failed => {}
            }
        }
    });
}

impl AppApplication {
    pub(crate) async fn defer_session_action_owned(
        &self,
        chat: String,
        current_session_id: String,
        action: String,
    ) -> Result<bool, GatewayApplicationError> {
        let current = match self.resolve_source_session_id(current_session_id).await {
            Ok(current) => current,
            Err(GatewayApplicationError::Public { status: 404, .. }) => return Ok(false),
            Err(error) => return Err(error),
        };
        // General is never archived or deleted; running that at once refuses it.
        let refused = chat == "general" && action != "stop";
        let waits = matches!(action.as_str(), "archive" | "delete" | "stop") && !refused;
        if chat != current || !waits && action != "unarchive" {
            return Ok(false);
        }
        self.storage
            .execute(move |db| record(db, &chat, &action))
            .await
            .map_err(app_error)
    }

    /// Whether a row could not be read or removed, so it is tried again.
    async fn settle_deferred_actions(&self) -> bool {
        let rows = match self.storage.read(deferred).await {
            Ok(rows) => rows,
            Err(error) => {
                tracing::warn!(%error, "Deferred conversation actions were not read");
                return true;
            }
        };
        let mut failed = false;
        for row in rows {
            let mut pause = false;
            match row.state.as_deref() {
                Some("delivered") => match self.run_deferred(&row).await {
                    Ok(()) => pause = row.action != "delete",
                    Err(error) => {
                        if self.dependencies.service_shutdown.is_cancelled() {
                            return false;
                        }
                        tracing::warn!(%error, "A deferred conversation action failed");
                    }
                },
                None | Some("failed" | "cancelled" | "runtime_fault") => {}
                Some(_) => continue,
            }
            if let Err(error) = self.forget_deferred(row, pause).await {
                tracing::warn!(%error, "A settled conversation action was not removed");
                failed = true;
            }
        }
        failed
    }

    async fn run_deferred(&self, row: &Deferred) -> Result<(), GatewayApplicationError> {
        let chat = row.chat_id.clone();
        let result = match row.action.as_str() {
            "archive" => self.archive_session_owned(chat, None).await.map(drop),
            "delete" => self.delete_session_owned(chat, true).await.map(drop),
            _ => self.stop_session_owned(chat).await,
        };
        match result {
            // A missing conversation is already done.
            Err(GatewayApplicationError::Public { code, .. }) if code == "session_not_found" => {
                Ok(())
            }
            result => result,
        }
    }

    /// Removing the row lets the conversation's queued messages start, unless
    /// `pause` holds them as after a Stop.
    async fn forget_deferred(
        &self,
        row: Deferred,
        pause: bool,
    ) -> Result<(), GatewayApplicationError> {
        let chat = row.chat_id.clone();
        let now = self.dependencies.identity_clock.now_iso();
        self.storage
            .execute(move |db| forget(db, &row, pause, &now))
            .await
            .map_err(app_error)?;
        self.queue_wake.chat(chat).await
    }
}

fn forget(
    db: &mut Connection,
    row: &Deferred,
    pause: bool,
    now: &str,
) -> Result<(), AppStorageError> {
    let tx = db.savepoint().map_err(AppStorageError::sqlite)?;
    tx.execute(
        "DELETE FROM app_session_deferred_actions \
         WHERE chat_id=?1 AND turn_id=?2 AND action=?3",
        params![row.chat_id, row.turn_id, row.action],
    )
    .map_err(AppStorageError::sqlite)?;
    let waiting = pause
        && tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM session_queued_messages \
                 WHERE chat_id=?1 AND state='queued')",
                [&row.chat_id],
                |found| found.get(0),
            )
            .map_err(AppStorageError::sqlite)?;
    if waiting {
        queue::pause(&tx, &row.chat_id, &row.turn_id, now)?;
    }
    tx.commit().map_err(AppStorageError::sqlite)
}

/// Holds `action` behind the chat's active turn, if it has one.
fn record(db: &mut Connection, chat: &str, action: &str) -> Result<bool, AppStorageError> {
    let tx = db.savepoint().map_err(AppStorageError::sqlite)?;
    let deferred = if action == "unarchive" {
        tx.execute(
            "DELETE FROM app_session_deferred_actions WHERE chat_id=?1 AND action='archive'",
            [chat],
        )
        .map_err(AppStorageError::sqlite)?;
        false
    } else if let Some(turn) = queue_dispatcher::active_turn(&tx, chat)? {
        tx.execute(
            "INSERT OR IGNORE INTO app_session_deferred_actions(chat_id,turn_id,action) \
             VALUES(?1,?2,?3)",
            params![chat, turn, action],
        )
        .map_err(AppStorageError::sqlite)?;
        true
    } else {
        false
    };
    tx.commit().map_err(AppStorageError::sqlite)?;
    Ok(deferred)
}

fn deferred(db: &Connection) -> Result<Vec<Deferred>, AppStorageError> {
    let mut statement = db
        .prepare_cached(
            "SELECT d.chat_id,d.turn_id,d.action,t.state FROM app_session_deferred_actions d \
             LEFT JOIN turns t ON t.id=d.turn_id ORDER BY d.rowid",
        )
        .map_err(AppStorageError::sqlite)?;
    statement
        .query_map([], |row| {
            Ok(Deferred {
                chat_id: row.get(0)?,
                turn_id: row.get(1)?,
                action: row.get(2)?,
                state: row.get(3)?,
            })
        })
        .map_err(AppStorageError::sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(AppStorageError::sqlite)
}
