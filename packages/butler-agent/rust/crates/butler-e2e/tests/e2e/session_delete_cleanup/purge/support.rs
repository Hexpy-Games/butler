//! What a purge must remove: a byte scan of the data folder and the rows each
//! store keys to a conversation. Read both only while the agent is stopped.
#![allow(dead_code, reason = "shared by several E2E test binaries")]
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "E2E assertions")]
use butler_e2e::e2e::{HarnessError, scenario::Scenario};
use butler_platform::sqlite;
use rusqlite::{Connection, params_from_iter};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

pub(crate) const APP: &str = "app-server/butler-client.sqlite";
pub(crate) const BTCC: &str = "agent-runtime/btcc.sqlite";
pub(crate) const CONVERSATIONS: &str = "runtime/conversation-store.sqlite";

pub(crate) fn needle() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// Every file below the data root, `-wal` files included, whose bytes hold
/// `needle`, as paths relative to the root.
pub(crate) fn holders(root: &Path, needle: &str) -> std::io::Result<Vec<PathBuf>> {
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
            } else if kind.is_file()
                && std::fs::read(&path)?
                    .windows(needle.len())
                    .any(|bytes| bytes == needle.as_bytes())
            {
                found.push(relative);
            }
        }
    }
    found.sort();
    Ok(found)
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
