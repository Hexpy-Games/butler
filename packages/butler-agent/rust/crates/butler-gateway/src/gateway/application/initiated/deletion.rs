//! What initiated rows keep of a chat once its messages can no longer reach it.
use super::super::AppStorageError;
use super::command_delivery::hour_start;
use rusqlite::{Connection, params};

/// Ids of the messages chat `?1` owns, also those a General archive holds by rowid range.
macro_rules! owned_messages {
    () => {
        "SELECT m.id FROM app_message_owners o CROSS JOIN messages m WHERE o.chat_id=?1 \
         AND m.chat_id=o.source_chat_id AND m.rowid BETWEEN o.first_rowid AND o.last_rowid"
    };
}

/// Chat `?1`'s rows. Rows of cleared General messages keep General's id, so
/// every row goes by its message too.
const ROWS: &str = concat!("(chat_id=?1 OR message_id IN (", owned_messages!(), "))");

/// Removes a deleted chat's rows and the schedule name stored for its replies,
/// while its messages still exist. A woken reply posted within the last hour
/// still counts against the hourly limit, so it stays as a row holding nothing
/// of the chat (a row of General stays General's); such rows from before that go
/// here too.
pub(in crate::gateway::application) fn delete_chat(
    db: &Connection,
    chat: &str,
    now: &str,
) -> Result<(), AppStorageError> {
    let since = hour_start(now)?;
    // Also of its queued messages: a schedule may have moved to another chat since.
    db.execute(
        concat!(
            "UPDATE app_automation_run_inputs SET title=NULL WHERE message_id IN (",
            owned_messages!(),
            " UNION SELECT client_message_id FROM session_queued_messages WHERE chat_id=?1)"
        ),
        [chat],
    )
    .map_err(AppStorageError::sqlite)?;
    db.execute(&format!("UPDATE app_initiated_messages SET id=lower(hex(randomblob(16))),chat_id=CASE WHEN chat_id=?1 THEN '' ELSE chat_id END,source_key='deleted:'||lower(hex(randomblob(16))),text='',payload_json='{{}}',message_id=NULL,reason=NULL,state='deleted' WHERE {ROWS} AND kind='command_event' AND posted_at>?2"), params![chat, since])
        .map_err(AppStorageError::sqlite)?;
    db.execute(
        &format!("DELETE FROM app_initiated_messages WHERE {ROWS} OR (kind='command_event' AND state='deleted' AND posted_at<=?2)"),
        params![chat, since],
    )
    .map_err(AppStorageError::sqlite)?;
    Ok(())
}

/// Empties the text of `chat`'s rows that have no message and will not get one,
/// and the schedule name of its queued messages that were deleted unaccepted:
/// deleting the messages' archive could not find them. State and posting time
/// stay, so they still count against the hourly limit.
pub(in crate::gateway::application) fn empty_undeliverable(
    db: &Connection,
    chat: &str,
) -> Result<(), AppStorageError> {
    db.execute(
        "UPDATE app_initiated_messages SET text='',payload_json='{}' WHERE chat_id=?1 \
         AND state NOT IN ('held','waiting','researching') \
         AND NOT EXISTS(SELECT 1 FROM messages m WHERE m.id=app_initiated_messages.message_id)",
        [chat],
    )
    .map_err(AppStorageError::sqlite)?;
    db.execute(
        "UPDATE app_automation_run_inputs SET title=NULL WHERE message_id IN (\
         SELECT q.client_message_id FROM session_queued_messages q \
         WHERE q.chat_id=?1 AND q.state='deleted' \
         AND NOT EXISTS(SELECT 1 FROM messages m WHERE m.id=q.client_message_id))",
        [chat],
    )
    .map_err(AppStorageError::sqlite)?;
    Ok(())
}
