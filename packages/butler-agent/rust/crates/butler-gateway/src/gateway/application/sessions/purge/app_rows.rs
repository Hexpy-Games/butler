//! What the App database and its files still hold after the chat's rows went.
//! Every transaction removes at most 256 rows.
use std::{collections::BTreeSet, path::PathBuf, sync::Arc};

use butler_platform::sqlite::{
    FtsErase, fts_erase_step, retry_truncate_wal, secure_delete, truncate_wal,
};
use rusqlite::{Connection, params, params_from_iter};
use sha2::{Digest, Sha256};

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
    WHERE type=?1 AND json_extract(payload_json,'$.session_id') \
    IN (SELECT value FROM json_each(?2)) LIMIT 256)";
const CHAT_ROWS: [&str; 4] = [
    "DELETE FROM app_transport_projection_staged_outbounds WHERE action_id IN \
     (SELECT action_id FROM app_transport_projection_staged_outbounds WHERE chat_id=?1 LIMIT 256)",
    "DELETE FROM app_work_monitor WHERE chat_id=?1",
    "DELETE FROM app_work_monitor_dirty WHERE chat_id=?1",
    "DELETE FROM app_initiated_messages WHERE chat_id=?1",
];
const PAGE_END: &str =
    "SELECT max(id) FROM (SELECT id FROM events WHERE id>?1 ORDER BY id LIMIT 256)";
const POSTED_MESSAGES: &str = "DELETE FROM app_initiated_messages \
    WHERE message_id IN (SELECT value FROM json_each(?1)) \
    AND message_id NOT IN (SELECT id FROM messages)";
/// Events that name their chat somewhere else than `$.session_id`, or one of
/// its turn-less messages. A notice posted again under a derived id is another
/// chat's message and stays.
const NAMING_EVENTS: &str = "WITH targets AS MATERIALIZED (
    SELECT value AS id, key FROM json_each(?3) WHERE value NOT IN (SELECT id FROM chats)
) DELETE FROM events WHERE id>?1 AND id<=?2
    AND type<>'session.permanently_deleted' AND (
    json_extract(payload_json,'$.chat_id') IN (SELECT id FROM targets) OR
    json_extract(payload_json,'$.session.id') IN (SELECT id FROM targets) OR
    json_extract(payload_json,'$.archived_session.id') IN (SELECT id FROM targets) OR
    json_extract(payload_json,'$.message.chat_id') IN (SELECT id FROM targets) OR
    json_extract(payload_json,'$.turn.chat_id') IN (SELECT id FROM targets) OR
    json_extract(payload_json,'$.automation.target_session_id') IN (SELECT id FROM targets) OR
    json_extract(payload_json,'$.target_session_id') IN (SELECT id FROM targets) OR
    (json_extract(payload_json,'$.message.id') IN (
        SELECT m.value FROM json_each(?4) j JOIN targets t ON t.key=j.key, json_each(j.value) m
    ) AND json_extract(payload_json,'$.message.id') NOT IN (SELECT id FROM messages)))";
/// The deletion notice stays, without what older builds put in it.
const DELETION_NOTICES: &str = "UPDATE events
    SET payload_json=json_object('session',json_object('id',json_extract(payload_json,'$.session.id')))
    WHERE id>?1 AND id<=?2 AND type='session.permanently_deleted'
    AND json_extract(payload_json,'$.session.id') IN (
        SELECT value FROM json_each(?3) WHERE value NOT IN (SELECT id FROM chats)
    ) AND payload_json<>json_object('session',json_object('id',json_extract(payload_json,'$.session.id')))";

pub(super) async fn purge(
    app: &AppApplication,
    chat: &str,
    session: &str,
    sessions: &BTreeSet<String>,
    turns: Vec<String>,
    messages: &str,
) -> Result<(), GatewayApplicationError> {
    for chunk in turns.chunks(TURN_CHUNK) {
        let ids = serde_json::to_string(chunk).map_err(GatewayApplicationError::internal_from)?;
        delete_all(app, TURN_EVENTS, vec![ids.clone()]).await?;
        delete_all(app, PROGRESS_IDENTITIES, vec![ids]).await?;
    }
    indexed_events(app, chat, sessions).await?;
    delete_all(app, POSTED_MESSAGES, vec![messages.to_owned()]).await?;
    for sql in CHAT_ROWS {
        delete_all(app, sql, vec![chat.to_owned()]).await?;
    }
    visits(app, chat).await?;
    transcript_spool(app, chat, session).await?;
    composer_draft(app, chat).await?;
    empty_wal(app).await
}

pub(super) async fn empty_wal(app: &AppApplication) -> Result<(), GatewayApplicationError> {
    let emptied = retry_truncate_wal(|| {
        app.storage
            .exclusive(|db| truncate_wal(db).map_err(AppStorageError::sqlite))
    })
    .await
    .map_err(app_error)?;
    if !emptied {
        tracing::debug!("The App database WAL is left for a later checkpoint");
    }
    Ok(())
}

/// What the deleted rows left in the search indexes, one step at a time. It
/// rewrites whole indexes, so it runs once for many chats.
pub(super) async fn erase_terms(app: &AppApplication) -> Result<(), GatewayApplicationError> {
    for table in [
        "messages_fts",
        "browser_history_fts",
        "browser_history_visit_fts",
    ] {
        let mut phase = FtsErase::Start;
        while phase != FtsErase::Done {
            // Outside the lane's batch transaction: the step is a transaction itself.
            phase = app
                .storage
                .exclusive(move |db| {
                    secure_delete(db, AppStorageError::sqlite, |db| {
                        fts_erase_step(db, table, phase).map_err(AppStorageError::sqlite)
                    })
                })
                .await
                .map_err(app_error)?;
        }
    }
    Ok(())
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
/// Some events name the runtime session and not the chat.
async fn indexed_events(
    app: &AppApplication,
    chat: &str,
    sessions: &BTreeSet<String>,
) -> Result<(), GatewayApplicationError> {
    let mut ids: BTreeSet<&str> = sessions.iter().map(String::as_str).collect();
    ids.insert(chat);
    let ids = serde_json::to_string(&ids).map_err(GatewayApplicationError::internal_from)?;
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
            delete_all(app, SESSION_EVENTS, vec![kind.clone(), ids.clone()]).await?;
        }
        after = kind;
    }
}

pub(super) async fn other_events(
    app: &AppApplication,
    targets: Vec<(String, String)>,
) -> Result<(), GatewayApplicationError> {
    let (chats, messages): (Vec<_>, Vec<_>) = targets.into_iter().unzip();
    let chats = serde_json::to_string(&chats).map_err(GatewayApplicationError::internal_from)?;
    let messages =
        serde_json::to_string(&messages).map_err(GatewayApplicationError::internal_from)?;
    let targets = Arc::new((chats, messages));
    let mut after = 0_i64;
    loop {
        let targets = targets.clone();
        let end = erasing(app, move |db| {
            let end: Option<i64> = db
                .query_row(PAGE_END, [after], |row| row.get(0))
                .map_err(AppStorageError::sqlite)?;
            if let Some(end) = end {
                db.execute(NAMING_EVENTS, params![after, end, targets.0, targets.1])
                    .map_err(AppStorageError::sqlite)?;
                db.execute(DELETION_NOTICES, params![after, end, targets.0])
                    .map_err(AppStorageError::sqlite)?;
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
    remove_if_present(path).await
}

/// The draft the desktop app keeps for the chat, named by a digest of its id.
async fn composer_draft(app: &AppApplication, chat: &str) -> Result<(), GatewayApplicationError> {
    let name = format!("{:x}.json", Sha256::digest(chat.as_bytes()));
    remove_if_present(app.butler_data.join("app/composer-drafts").join(name)).await
}

async fn remove_if_present(path: PathBuf) -> Result<(), GatewayApplicationError> {
    tokio::task::spawn_blocking(move || match std::fs::remove_file(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    })
    .await
    .map_err(GatewayApplicationError::internal_from)?
    .map_err(GatewayApplicationError::internal_from)
}
