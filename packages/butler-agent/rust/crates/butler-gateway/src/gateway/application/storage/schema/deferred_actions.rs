//! Actions on a replying conversation that wait for its reply.

use rusqlite::Connection;

use super::AppStorageError;

pub(super) fn create(connection: &Connection) -> Result<(), AppStorageError> {
    connection
        .execute_batch(
            "CREATE TABLE IF NOT EXISTS app_session_deferred_actions(
               chat_id TEXT NOT NULL, turn_id TEXT NOT NULL,
               action TEXT NOT NULL CHECK(action IN ('archive','delete','stop')),
               PRIMARY KEY(chat_id,turn_id,action))",
        )
        .map_err(AppStorageError::sqlite)
}
