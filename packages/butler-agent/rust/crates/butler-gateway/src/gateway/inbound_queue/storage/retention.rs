//! Startup retention for settled inbound records.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use super::io::io_error;
use crate::gateway::inbound_queue::QueueResult;

const RETENTION: Duration = Duration::from_hours(720);
const RENEW_AFTER: Duration = Duration::from_hours(24);

fn age(path: &Path) -> Option<Duration> {
    let modified = fs::metadata(path).ok()?.modified().ok()?;
    SystemTime::now().duration_since(modified).ok()
}

pub(super) fn renew(path: &Path) {
    if age(path).is_some_and(|age| age >= RENEW_AFTER)
        && let Ok(file) = fs::File::options().write(true).open(path)
    {
        let _ = file.set_modified(SystemTime::now());
    }
}

pub(in crate::gateway::inbound_queue) fn terminal_files(root: &Path) -> QueueResult<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for state in ["failed", "processed"] {
        let entries = match fs::read_dir(root.join(state)) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(io_error(error)),
        };
        for entry in entries {
            paths.push(entry.map_err(io_error)?.path());
        }
    }
    Ok(paths)
}

pub(in crate::gateway::inbound_queue) fn remove_expired(root: &Path, path: &Path) {
    if age(path).is_none_or(|age| age < RETENTION) {
        return;
    }
    let Some(name) = path.file_name() else {
        return;
    };
    // Recovery requeues an interrupted failure unless its processed record
    // exists, so the processed record must outlive the failure.
    if ["pending", "processing", "failed"].iter().any(|state| {
        let other = root.join(state).join(name);
        other != path && other.exists()
    }) {
        return;
    }
    let _ = fs::remove_file(path);
}
