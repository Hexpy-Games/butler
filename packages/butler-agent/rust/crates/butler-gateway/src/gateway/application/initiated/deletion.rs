//! The initiated rows that go with a permanently deleted chat.
use super::super::AppStorageError;
use super::command_delivery::hour_start;
use rusqlite::{Connection, params};

/// Chat `?1`'s rows. Cleared General messages move to an archive by rowid range
/// while their command and connector rows keep General's id, so those go by message.
const ROWS: &str = "(chat_id=?1 OR chat_id='general' AND kind IN ('command_event','connector_event') AND EXISTS(SELECT 1 FROM app_general_history h JOIN messages m ON m.id=app_initiated_messages.message_id AND m.rowid BETWEEN h.first_rowid AND h.last_rowid WHERE h.archive_id=?1))";

/// Removes a deleted chat's rows, while its messages still exist. A woken reply
/// posted within the last hour still counts against the hourly limit, so it
/// stays as a row holding nothing of the chat; such rows from before that go here too.
pub(in crate::gateway::application) fn delete_chat(
    db: &Connection,
    chat: &str,
    now: &str,
) -> Result<(), AppStorageError> {
    let since = hour_start(now)?;
    db.execute(&format!("UPDATE app_initiated_messages SET id=lower(hex(randomblob(16))),chat_id='',source_key='deleted:'||lower(hex(randomblob(16))),text='',payload_json='{{}}',message_id=NULL,reason=NULL,state='deleted' WHERE {ROWS} AND kind='command_event' AND posted_at>?2"), params![chat, since])
        .map_err(AppStorageError::sqlite)?;
    db.execute(
        &format!("DELETE FROM app_initiated_messages WHERE {ROWS} OR (kind='command_event' AND state='deleted' AND posted_at<=?2)"),
        params![chat, since],
    )
    .map_err(AppStorageError::sqlite)?;
    Ok(())
}
