//! Removes the work streams, todo lists and journals of deleted sessions.
use std::{
    collections::{BTreeSet, HashSet},
    fs, io,
    path::{Path, PathBuf},
};

use butler_platform::data_paths::WORK_STREAMS;
use butler_turn::btcc::BtccError;
use serde_json::Value;

use super::{storage::Store, support::*};

const JOURNALS: [&str; 2] = [
    "workstream-plan-transactions",
    "workstream-reporting-transactions",
];
const RECEIPTS: &str = "workstream-plan-amendment-receipts";

impl Store {
    pub(super) fn purge_sessions(&self, sessions: &BTreeSet<String>) -> Result<(), BtccError> {
        self.recover_pending()?;
        self.purge_streams(sessions)?;
        for journals in JOURNALS {
            self.purge_journals(&self.root.join(journals), sessions)?;
        }
        Ok(())
    }

    /// A todo list goes only when no stream that stays names it. It is removed
    /// before its stream, so a repeat still finds it.
    fn purge_streams(&self, sessions: &BTreeSet<String>) -> Result<(), BtccError> {
        let mut owned = Vec::new();
        let mut kept_lists = HashSet::new();
        for (_, record) in readable(&self.root.join(WORK_STREAMS))? {
            if owned_by(&record, sessions) {
                owned.extend(string(&record, "id"));
            } else {
                kept_lists.extend(string(&record, "todo_list_id"));
            }
        }
        for id in owned {
            self.with_lock(&id, "session_purge", |current| {
                let Some(current) = current.filter(|record| owned_by(record, sessions)) else {
                    return Ok(());
                };
                if let Some(list) = string(&current, "todo_list_id")
                    && !kept_lists.contains(&list)
                {
                    remove(&self.root.join("todos").join(record_name(&list)))?;
                }
                remove(&self.root.join(WORK_STREAMS).join(record_name(&id)))
            })?;
        }
        Ok(())
    }

    /// A journal holds both versions of a stream; its receipt goes with it.
    fn purge_journals(
        &self,
        directory: &Path,
        sessions: &BTreeSet<String>,
    ) -> Result<(), BtccError> {
        for (path, journal) in readable(directory)? {
            let ours = ["before_workstream", "after_workstream"]
                .iter()
                .all(|side| owned_by(&journal[*side], sessions));
            if !ours {
                continue;
            }
            if let Some(receipt) = string(&journal["receipt"], "receipt_id") {
                safe_id(&receipt, 160)?;
                remove(&self.root.join(RECEIPTS).join(record_name(&receipt)))?;
            }
            remove(&path)?;
        }
        Ok(())
    }
}

fn owned_by(record: &Value, sessions: &BTreeSet<String>) -> bool {
    string(record, "owner_session_id").is_some_and(|owner| sessions.contains(&owner))
}

/// The JSON files of a folder. One that cannot be read is left where it is.
fn readable(directory: &Path) -> Result<Vec<(PathBuf, Value)>, BtccError> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(io_error(error)),
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry.map_err(io_error)?.path();
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        match read_object(&path) {
            Ok(Some(value)) => files.push((path, value)),
            _ => tracing::warn!(path = %path.display(), "An unreadable work file was left"),
        }
    }
    Ok(files)
}

fn remove(path: &Path) -> Result<(), BtccError> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(io_error(error)),
        _ => Ok(()),
    }
}
