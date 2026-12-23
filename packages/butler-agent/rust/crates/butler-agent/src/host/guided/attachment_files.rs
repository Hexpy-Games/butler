//! Conversation-scoped file-read authority from current and sent message files.
use butler_models::models::message_file_path;
use butler_platform::data_paths::APP_DB;
use butler_turn::btcc::AttachmentRef;
use rusqlite::OpenFlags;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(super) fn turn_ids(context: &serde_json::Value) -> Vec<String> {
    let attachments: Vec<AttachmentRef> = context
        .get("attachments")
        .cloned()
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default();
    attachments
        .into_iter()
        .map(|attachment| attachment.id)
        .collect()
}

pub(super) fn readable(data: &Path, owner_session: &str, turn_ids: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut ids: Vec<_> = turn_ids
        .iter()
        .filter(|id| seen.insert((*id).clone()))
        .cloned()
        .collect();
    let path = data.join(APP_DB);
    if !path.exists() {
        return ids;
    }
    let sent = || -> rusqlite::Result<Vec<String>> {
        let db = butler_platform::sqlite::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.busy_timeout(Duration::from_secs(1))?;
        let mut query = db.prepare(
            "WITH chat AS (
               SELECT id FROM chats WHERE runtime_session_hint=?1
               UNION SELECT id FROM chats WHERE id=?2 AND runtime_session_hint IS NULL
                 AND NOT EXISTS (SELECT 1 FROM chats WHERE runtime_session_hint=?1)
             )
             SELECT f.id, f.created_at FROM chat JOIN message_files f
               INDEXED BY message_files_owner_idx
               ON f.owner_session_id=chat.id AND f.message_id IS NOT NULL
             UNION
             SELECT f.id, f.created_at FROM message_files f INDEXED BY message_files_owner_idx
               JOIN messages m ON m.id=f.message_id
               JOIN chat JOIN app_message_owners o ON o.chat_id=chat.id AND o.source_chat_id=m.chat_id
                 AND m.rowid BETWEEN o.first_rowid AND o.last_rowid
               WHERE f.owner_session_id IS NULL AND f.message_id IS NOT NULL
             ORDER BY created_at DESC",
        )?;
        let fallback = owner_session
            .strip_prefix("butler/app-")
            .unwrap_or(owner_session);
        query
            .query_map([owner_session, fallback], |row| row.get(0))?
            .collect()
    };
    match sent() {
        Ok(sent) => ids.extend(sent.into_iter().filter(|id| seen.insert(id.clone()))),
        Err(error) => tracing::warn!(%error, "could not read conversation attachment ids"),
    }
    ids
}

pub(super) fn paths(data: &Path, ids: &[String]) -> Vec<PathBuf> {
    ids.iter()
        .filter_map(|id| message_file_path(data, id))
        .flat_map(|path| {
            let mut sidecar = path.as_os_str().to_os_string();
            sidecar.push(".txt");
            [path, PathBuf::from(sidecar)]
        })
        .collect()
}
