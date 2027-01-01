//! Find Claude Code conversation files in the signed-in account.

use std::collections::HashMap;
use std::fs::{self, DirEntry};
use std::path::PathBuf;
use std::time::SystemTime;

use crate::agent_homes::import_account_dirs;

/// A conversation file found in a Claude Code project folder.
pub struct SessionFile {
    /// Session identifier from the filename.
    pub id: String,
    /// Full path in the account's Claude Code folders.
    pub path: PathBuf,
    /// Time the file was last modified.
    pub modified: SystemTime,
}

/// Lists sessions one folder below `.claude/projects`, newest per identifier.
pub fn list() -> Vec<SessionFile> {
    let mut sessions = HashMap::<String, SessionFile>::new();
    for file in session_files() {
        if sessions
            .get(&file.id)
            .is_none_or(|known| known.modified < file.modified)
        {
            sessions.insert(file.id.clone(), file);
        }
    }
    sessions.into_values().collect()
}

/// Returns whether any valid session file exists.
pub fn any() -> bool {
    session_files().next().is_some()
}

fn session_files() -> impl Iterator<Item = SessionFile> {
    import_account_dirs()
        .and_then(|dirs| fs::read_dir(dirs.home.join(".claude/projects")).ok())
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| fs::read_dir(entry.path()).ok())
        .flatten()
        .filter_map(|entry| session_file(&entry.ok()?))
}

fn session_file(entry: &DirEntry) -> Option<SessionFile> {
    if !entry.file_type().ok()?.is_file() {
        return None;
    }
    let name = entry.file_name();
    let id = name.to_str()?.strip_suffix(".jsonl")?;
    if !(1..=64).contains(&id.len())
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return None;
    }
    let metadata = entry.metadata().ok()?;
    Some(SessionFile {
        id: id.to_owned(),
        path: entry.path(),
        modified: metadata.modified().ok()?,
    })
}
