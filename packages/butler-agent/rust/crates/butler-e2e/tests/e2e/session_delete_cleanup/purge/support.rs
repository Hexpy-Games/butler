//! What a purge must remove: a scan of the data folder and the rows each
//! store keys to a conversation. Read both only while the agent is stopped.
#![allow(dead_code, reason = "shared by several E2E test binaries")]
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "E2E assertions")]
use butler_e2e::e2e::{HarnessError, scenario::Scenario};
use butler_platform::sqlite;
use regex::bytes::Regex;
use rusqlite::{Connection, OpenFlags, params_from_iter, types::ValueRef};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
};

pub(crate) const APP: &str = "app-server/butler-client.sqlite";
pub(crate) const BTCC: &str = "agent-runtime/btcc.sqlite";
pub(crate) const CONVERSATIONS: &str = "runtime/conversation-store.sqlite";

pub(crate) fn needle() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// What below the data root can still be read and holds `needle`, as paths
/// relative to the root. A database is searched row by row and reports
/// `<file>:<table>`: freed pages may keep bytes from before the deletion, but
/// no query can return them. Every other file is searched byte by byte. The
/// first 8 characters of a [`needle`] are not searched for: an FTS5 page stores
/// a word without the letters it shares with the word before it.
pub(crate) fn holders(root: &Path, needle: &str) -> Result<Vec<PathBuf>, HarnessError> {
    let needle = Regex::new(&regex::escape(&needle[8..])).expect("an escaped needle is a pattern");
    let mut found = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder)? {
            let entry = entry?;
            let path = entry.path();
            let relative = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
            // Agent logs are diagnostics, not the chat's stored data.
            if relative == Path::new("logs") {
                continue;
            }
            let kind = entry.file_type()?;
            if kind.is_dir() {
                folders.push(path);
            } else if kind.is_file() && !belongs_to_database(&path)? {
                let bytes = std::fs::read(&path)?;
                if is_database(&bytes) {
                    for table in tables_holding(&path, &needle)? {
                        found.push(format!("{}:{table}", relative.display()).into());
                    }
                } else if needle.is_match(&bytes) {
                    found.push(relative);
                }
            }
        }
    }
    found.sort();
    Ok(found)
}

fn is_database(bytes: &[u8]) -> bool {
    bytes.starts_with(b"SQLite format 3\0")
}

/// A `-wal` or `-shm` file is read through its database, not on its own.
fn belongs_to_database(path: &Path) -> std::io::Result<bool> {
    let name = path.to_string_lossy();
    let Some(base) = name
        .strip_suffix("-wal")
        .or_else(|| name.strip_suffix("-shm"))
    else {
        return Ok(false);
    };
    match std::fs::File::open(base) {
        Ok(file) => {
            let mut header = Vec::new();
            file.take(16).read_to_end(&mut header)?;
            Ok(is_database(&header))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// The tables, FTS shadow tables included, with `needle` in a text or blob.
fn tables_holding(path: &Path, needle: &Regex) -> Result<Vec<String>, HarnessError> {
    let db = sqlite::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let tables: Vec<String> = db
        .prepare("SELECT name FROM sqlite_master WHERE type='table'")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let mut holding = Vec::new();
    for table in tables {
        let mut query = db.prepare(&format!("SELECT * FROM \"{table}\""))?;
        let columns = query.column_count();
        let mut rows = query.query([])?;
        'rows: while let Some(row) = rows.next()? {
            for column in 0..columns {
                if let ValueRef::Text(value) | ValueRef::Blob(value) = row.get_ref(column)?
                    && needle.is_match(value)
                {
                    holding.push(table.clone());
                    break 'rows;
                }
            }
        }
    }
    Ok(holding)
}

pub(crate) fn open(s: &Scenario, store: &str) -> Result<sqlite::Connection, HarnessError> {
    Ok(sqlite::open(s.sandbox.data.join(store))?)
}

pub(crate) fn scalar(db: &Connection, sql: &str, key: &str) -> Result<i64, HarnessError> {
    Ok(db.query_row(sql, [key], |row| row.get(0))?)
}

pub(crate) fn strings(db: &Connection, sql: &str, key: &str) -> Result<Vec<String>, HarnessError> {
    Ok(db
        .prepare(sql)?
        .query_map([key], |row| row.get(0))?
        .collect::<Result<_, _>>()?)
}

/// Rows per table in which any column equals one of `keys`.
pub(crate) fn keyed(
    db: &Connection,
    keys: &[String],
) -> Result<BTreeMap<String, i64>, HarnessError> {
    let tables: Vec<String> = db
        .prepare(
            "SELECT name FROM sqlite_master WHERE type='table' \
             AND sql NOT LIKE 'CREATE VIRTUAL%' AND name NOT LIKE '%_fts%'",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let marks = vec!["?"; keys.len()].join(",");
    let mut counts = BTreeMap::new();
    for table in tables {
        let columns = strings(db, "SELECT name FROM pragma_table_info(?1)", &table)?;
        let tests: Vec<String> = columns
            .iter()
            .map(|column| format!("\"{column}\" IN ({marks})"))
            .collect();
        let sql = format!(
            "SELECT count(*) FROM \"{table}\" WHERE {}",
            tests.join(" OR ")
        );
        let values = std::iter::repeat_n(keys, columns.len()).flatten();
        let count: i64 = db.query_row(&sql, params_from_iter(values), |row| row.get(0))?;
        if count > 0 {
            counts.insert(table, count);
        }
    }
    Ok(counts)
}

/// The ids one chat is stored under: its own, its runtime session, its
/// conversation and its turns.
pub(crate) fn chat_keys(s: &Scenario, chat: &str) -> Result<Vec<String>, HarnessError> {
    let app = open(s, APP)?;
    let hint: String = app.query_row(
        "SELECT COALESCE(runtime_session_hint,'butler/app-'||id) FROM chats WHERE id=?1",
        [chat],
        |row| row.get(0),
    )?;
    let mut keys = vec![chat.to_owned(), hint.clone()];
    keys.extend(strings(
        &app,
        "SELECT id FROM turns WHERE chat_id=?1",
        chat,
    )?);
    keys.extend(strings(
        &*open(s, CONVERSATIONS)?,
        "SELECT conversation_session_id FROM conversation_bindings WHERE external_session_id=?1",
        &hint,
    )?);
    keys.extend(strings(
        &*open(s, BTCC)?,
        "SELECT turn_id FROM btcc_turns WHERE session_id=?1",
        &hint,
    )?);
    Ok(keys)
}

/// [`keyed`] across the App, turn and conversation stores.
pub(crate) fn chat_rows(
    s: &Scenario,
    keys: &[String],
) -> Result<Vec<BTreeMap<String, i64>>, HarnessError> {
    [APP, BTCC, CONVERSATIONS]
        .into_iter()
        .map(|store| keyed(&*open(s, store)?, keys))
        .collect()
}

/// A standing "allow" of each kind, given in `session`.
pub(crate) fn seed_allows(s: &Scenario, session: &str) -> Result<(), HarnessError> {
    let scope = r#"{"capability":"manage_conversation_sessions","kind":"session_delete"}"#;
    let scope = format!("{:x}", Sha256::digest(scope.as_bytes()));
    open(s, BTCC)?.execute(
        "INSERT INTO btcc_conversation_permissions(grant_ref,owner_session_id,workspace_path,scope_key,title,description,created_at)
         VALUES('seeded',?1,'',?2,'Delete','Delete','2026-01-01')",
        [session, &scope],
    )?;
    open(s, BTCC)?.execute(
        "INSERT INTO btcc_permission_rules(rule_id,effect,kind,pattern,owner_session_id,created_at)
         VALUES('rule-seeded','allow','command_prefix','ls',?1,'2026-01-01')",
        [session],
    )?;
    Ok(())
}

/// The active conversation permissions and permission rules of `session`.
pub(crate) fn active_allows(s: &Scenario, session: &str) -> Result<[i64; 2], HarnessError> {
    let db = open(s, BTCC)?;
    let active = |table: &str| {
        let sql = format!(
            "SELECT count(*) FROM {table} WHERE owner_session_id=?1 AND revoked_at IS NULL"
        );
        scalar(&db, &sql, session)
    };
    Ok([
        active("btcc_conversation_permissions")?,
        active("btcc_permission_rules")?,
    ])
}

/// Rows of General that hold `needle` and have no message: a failed command
/// event, one whose queued message is not accepted yet and a held work result.
/// A held proposal that holds `kept` is General's to post after a clear. Also a
/// queued message of a schedule run of that name.
pub(crate) fn seed_unposted(s: &Scenario, needle: &str, kept: &str) -> Result<(), HarnessError> {
    let db = open(s, APP)?;
    let at = "2026-01-01T00:00:00.000Z";
    let later = "2999-01-01T00:00:00.000Z";
    let message = self::needle();
    for (kind, state, text, message_id) in [
        ("command_event", "failed", needle, None),
        ("command_event", "posted", needle, Some(&message)),
        ("work_result", "held", needle, None),
        ("pattern_proposal", "held", kept, None),
    ] {
        let payload = serde_json::json!({"title":text}).to_string();
        db.execute(
            "INSERT INTO app_initiated_messages(id,chat_id,kind,source_key,text,payload_json,\
             state,message_id,created_at,next_attempt_at) VALUES(?1,'general',?2,?1,?3,?4,?5,\
             ?6,?7,?8)",
            rusqlite::params![
                self::needle(),
                kind,
                text,
                payload,
                state,
                message_id,
                at,
                later
            ],
        )?;
    }
    db.execute(
        "INSERT INTO session_queued_messages(id,chat_id,text,client_message_id,controls_json,\
         attachments_json,state,created_at,updated_at) \
         VALUES(?1,'general',?2,?3,'{}','[]','queued',?4,?4)",
        [&self::needle(), needle, &message, at],
    )?;
    seed_queued_run(s, "general", "queued", needle)?;
    Ok(())
}

/// A message of `chat` in `state` that no turn took, of a run named `needle`
/// whose schedule posts in General: the chat it moved to. It needs the schedule
/// the [`super::twin::seed_triggers`] rows belong to.
pub(crate) fn seed_queued_run(
    s: &Scenario,
    chat: &str,
    state: &str,
    needle: &str,
) -> Result<(), HarnessError> {
    let db = open(s, APP)?;
    let at = "2026-01-01T00:00:00.000Z";
    let (run, queued) = (self::needle(), self::needle());
    db.execute(
        "INSERT INTO session_queued_messages(id,chat_id,text,client_message_id,controls_json,\
         attachments_json,state,created_at,updated_at) \
         VALUES(?1,?2,?3,?1,'{}','[]',?4,?5,?5)",
        [&queued, chat, needle, state, at],
    )?;
    db.execute(
        "INSERT INTO app_automation_runs(id,automation_id,target_session_id,state,trigger,\
         started_at) VALUES(?1,'seeded','general','delivered','manual',?2)",
        [&run, at],
    )?;
    db.execute(
        "INSERT INTO app_automation_run_inputs(message_id,run_id,title) VALUES(?1,?2,?3)",
        [&queued, &run, needle],
    )?;
    Ok(())
}

/// The state and text of General's rows that hold `needle` as their text.
pub(crate) fn unposted_rows(s: &Scenario, needle: &str) -> Result<Vec<String>, HarnessError> {
    strings(
        &*open(s, APP)?,
        "SELECT json_array(chat_id,kind,state,text,payload_json) \
         FROM app_initiated_messages WHERE text=?1",
        needle,
    )
}
