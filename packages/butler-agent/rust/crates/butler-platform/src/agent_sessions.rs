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
    /// Length in bytes at discovery time.
    pub bytes: u64,
}

/// Lists sessions one folder below `.claude/projects`, newest per identifier.
pub fn list() -> Vec<SessionFile> {
    let Some(dirs) = import_account_dirs() else {
        return Vec::new();
    };
    let Ok(projects) = fs::read_dir(dirs.home.join(".claude/projects")) else {
        return Vec::new();
    };
    let mut sessions = HashMap::<String, SessionFile>::new();
    for project in projects.flatten() {
        if !project.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let Ok(files) = fs::read_dir(project.path()) else {
            continue;
        };
        for file in files.flatten().filter_map(session_file) {
            if sessions
                .get(&file.id)
                .is_none_or(|known| known.modified < file.modified)
            {
                sessions.insert(file.id.clone(), file);
            }
        }
    }
    sessions.into_values().collect()
}

/// Resolves a session identifier against the discovered files.
pub fn find(id: &str) -> Option<SessionFile> {
    list().into_iter().find(|file| file.id == id)
}

fn session_file(entry: DirEntry) -> Option<SessionFile> {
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
        bytes: metadata.len(),
    })
}
