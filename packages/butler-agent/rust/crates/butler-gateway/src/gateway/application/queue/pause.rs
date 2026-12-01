//! The user's Stop: the chat's queue waits until the user's own input.

use rusqlite::{Connection, OptionalExtension, params};

use super::super::{
    AppApplication, GatewayApplicationError, app_error,
    storage::{AppStorageError, CachedSql},
};

/// Pauses the session's queue after the user stopped `turn_id`. Every Stop gets
/// its own id; `turn_id` cannot identify one, since the same turn can be stopped
/// again after a resume.
pub(in crate::gateway::application) fn pause(
    connection: &Connection,
    chat_id: &str,
    turn_id: &str,
    now: &str,
) -> Result<(), AppStorageError> {
    connection
        .execute_cached(
            "INSERT INTO session_queue_pauses(chat_id,turn_id,created_at,stop_id) \
             VALUES(?1,?2,?3,lower(hex(randomblob(16)))) \
             ON CONFLICT(chat_id) DO UPDATE SET turn_id=excluded.turn_id,\
             created_at=excluded.created_at,stop_id=excluded.stop_id",
            params![chat_id, turn_id, now],
        )
        .map_err(AppStorageError::sqlite)?;
    Ok(())
}

/// The Stop the chat waits behind.
pub(in crate::gateway::application) fn stop_id(
    connection: &Connection,
    chat_id: &str,
) -> Result<Option<String>, AppStorageError> {
    connection
        .query_row_cached(
            "SELECT stop_id FROM session_queue_pauses WHERE chat_id=?1",
            [chat_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(AppStorageError::sqlite)
}

/// Explicit user input resumes the durable session queue.
pub(in crate::gateway::application) fn resume(
    connection: &Connection,
    chat_id: &str,
) -> Result<(), AppStorageError> {
    connection
        .execute_cached(
            "DELETE FROM session_queue_pauses WHERE chat_id=?1",
            [chat_id],
        )
        .map_err(AppStorageError::sqlite)?;
    Ok(())
}

/// Resumes the queue only if it still waits behind this Stop.
fn resume_if(connection: &Connection, chat_id: &str, stop: &str) -> Result<(), AppStorageError> {
    connection
        .execute_cached(
            "DELETE FROM session_queue_pauses WHERE chat_id=?1 AND stop_id=?2",
            params![chat_id, stop],
        )
        .map_err(AppStorageError::sqlite)?;
    Ok(())
}

impl AppApplication {
    /// The Stop a user's click found, read when the click arrives.
    pub(in crate::gateway::application) async fn current_stop(
        &self,
        chat: &str,
    ) -> Result<Option<String>, GatewayApplicationError> {
        let chat = chat.to_owned();
        self.storage
            .read(move |db| stop_id(db, &chat))
            .await
            .map_err(app_error)
    }

    /// Ends the Stop the click found; a later Stop has another id and stands.
    pub(in crate::gateway::application) async fn release_stop(
        &self,
        chat: &str,
        stop: String,
    ) -> Result<(), GatewayApplicationError> {
        let target = chat.to_owned();
        self.storage
            .execute(move |db| resume_if(db, &target, &stop))
            .await
            .map_err(app_error)?;
        self.queue_wake.chat(chat.to_owned()).await
    }
}
