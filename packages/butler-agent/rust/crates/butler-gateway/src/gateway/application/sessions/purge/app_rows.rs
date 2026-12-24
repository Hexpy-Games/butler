//! What the App database and its files still hold after the chat's rows went.
//! Every transaction removes at most 256 rows.
use butler_platform::sqlite::{fts_secure_delete, secure_delete, truncate_wal};
use rusqlite::{Connection, params, params_from_iter};

use crate::gateway::{
    GatewayApplicationError,
    application::{
        AppApplication, app_error, projection,
        storage::{AppStorageError, history},
    },
};

const TURN_CHUNK: usize = 64;

const TURN_EVENTS: &str = "DELETE FROM events WHERE id IN (SELECT id FROM events \
    WHERE turn_id IN (SELECT value FROM json_each(?1)) AND turn_id<>'' LIMIT 256)";
const PROGRESS_IDENTITIES: &str = "DELETE FROM app_progress_row_identities \
    WHERE (turn_id,row_json) IN (SELECT turn_id,row_json FROM app_progress_row_identities \
    WHERE turn_id IN (SELECT value FROM json_each(?1)) LIMIT 256)";
const SESSION_EVENTS: &str = "DELETE FROM events WHERE id IN (SELECT id FROM events \
    WHERE type=?1 AND json_extract(payload_json,'$.session_id')=?2 LIMIT 256)";
const CHAT_ROWS: [&str; 3] = [
    "DELETE FROM app_transport_projection_staged_outbounds WHERE action_id IN \
     (SELECT action_id FROM app_transport_projection_staged_outbounds WHERE chat_id=?1 LIMIT 256)",
    "DELETE FROM app_work_monitor WHERE chat_id=?1",
    "DELETE FROM app_work_monitor_dirty WHERE chat_id=?1",
];
const PAGE_END: &str =
    "SELECT max(id) FROM (SELECT id FROM events WHERE id>?1 ORDER BY id LIMIT 256)";
/// Events that name their chat somewhere else than `$.session_id`.
const NAMING_EVENTS: &str = "DELETE FROM events WHERE id>?1 AND id<=?2 \
    AND type<>'session.permanently_deleted' AND ?3 IN (\
    json_extract(payload_json,'$.chat_id'),\
    json_extract(payload_json,'$.session.id'),\
    json_extract(payload_json,'$.archived_session.id'),\
    json_extract(payload_json,'$.message.chat_id'),\
    json_extract(payload_json,'$.turn.chat_id'),\
    json_extract(payload_json,'$.automation.target_session_id'),\
    json_extract(payload_json,'$.target_session_id'))";
/// The deletion notice stays, without what older builds put in it.
const DELETION_NOTICES: &str = "UPDATE events \
    SET payload_json=json_object('session',json_object('id',?3)) WHERE id>?1 AND id<=?2 \
    AND type='session.permanently_deleted' AND json_extract(payload_json,'$.session.id')=?3 \
    AND payload_json<>json_object('session',json_object('id',?3))";

pub(super) async fn purge(
    app: &AppApplication,
    chat: &str,
    session: &str,
    turns: Vec<String>,
) -> Result<(), GatewayApplicationError> {
    for chunk in turns.chunks(TURN_CHUNK) {
        let ids = serde_json::to_string(chunk).map_err(GatewayApplicationError::internal_from)?;
        delete_all(app, TURN_EVENTS, vec![ids.clone()]).await?;
        delete_all(app, PROGRESS_IDENTITIES, vec![ids]).await?;
    }
    indexed_events(app, chat).await?;
    other_events(app, chat).await?;
    for sql in CHAT_ROWS {
        delete_all(app, sql, vec![chat.to_owned()]).await?;
    }
    visits(app, chat).await?;
    transcript_spool(app, chat, session).await?;
    app.storage
        .exclusive(|db| truncate_wal(db).map_err(AppStorageError::sqlite))
        .await
        .map_err(app_error)
}

/// Runs one bounded statement under `secure_delete`.
async fn erasing<T: Send + 'static>(
    app: &AppApplication,
    work: impl FnOnce(&mut Connection) -> Result<T, AppStorageError> + Send + 'static,
) -> Result<T, GatewayApplicationError> {
    app.storage
        .execute(move |db| secure_delete(db, AppStorageError::sqlite, work))
        .await
        .map_err(app_error)
}

async fn delete_all(
    app: &AppApplication,
    sql: &'static str,
    values: Vec<String>,
) -> Result<(), GatewayApplicationError> {
    loop {
        let values = values.clone();
        let changed = erasing(app, move |db| {
            db.execute(sql, params_from_iter(&values))
                .map_err(AppStorageError::sqlite)
        })
        .await?;
        if changed == 0 {
            return Ok(());
        }
    }
}

/// Walks the event types through their index, so each delete stays indexed.
async fn indexed_events(app: &AppApplication, chat: &str) -> Result<(), GatewayApplicationError> {
    let mut after = String::new();
    loop {
        let cursor = after.clone();
        let next: Option<String> = app
            .storage
            .read(move |db| {
                db.query_row(
                    "SELECT min(type) FROM events WHERE type>?1",
                    [cursor],
                    |row| row.get(0),
                )
                .map_err(AppStorageError::sqlite)
            })
            .await
            .map_err(app_error)?;
        let Some(kind) = next else {
            return Ok(());
        };
        if kind != "session.permanently_deleted" {
            delete_all(app, SESSION_EVENTS, vec![kind.clone(), chat.to_owned()]).await?;
        }
        after = kind;
    }
}

async fn other_events(app: &AppApplication, chat: &str) -> Result<(), GatewayApplicationError> {
    let mut after = 0_i64;
    loop {
        let chat = chat.to_owned();
        let end = erasing(app, move |db| {
            let end: Option<i64> = db
                .query_row(PAGE_END, [after], |row| row.get(0))
                .map_err(AppStorageError::sqlite)?;
            if let Some(end) = end {
                for sql in [NAMING_EVENTS, DELETION_NOTICES] {
                    db.execute(sql, params![after, end, chat])
                        .map_err(AppStorageError::sqlite)?;
                }
            }
            Ok(end)
        })
        .await?;
        match end {
            Some(end) => after = end,
            None => return Ok(()),
        }
    }
}

async fn visits(app: &AppApplication, chat: &str) -> Result<(), GatewayApplicationError> {
    loop {
        let chat = chat.to_owned();
        let removed = erasing(app, move |db| {
            for table in ["browser_history_visit_fts", "browser_history_fts"] {
                fts_secure_delete(db, table).map_err(AppStorageError::sqlite)?;
            }
            history::delete_conversation_visits(db, &chat)
        })
        .await?;
        if removed == 0 {
            return Ok(());
        }
    }
}

/// The temporary projection file of the chat's transcript.
async fn transcript_spool(
    app: &AppApplication,
    chat: &str,
    session: &str,
) -> Result<(), GatewayApplicationError> {
    let path = projection::spool_file(&app.butler_data, chat, session);
    tokio::task::spawn_blocking(move || match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    })
    .await
    .map_err(GatewayApplicationError::internal_from)?
    .map_err(GatewayApplicationError::internal_from)
}
