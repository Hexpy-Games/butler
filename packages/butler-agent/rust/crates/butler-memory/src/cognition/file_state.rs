use std::{fs, path::PathBuf, time::SystemTime};

/// File metadata used to detect input changes between attempts.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct FileState(Vec<(PathBuf, Option<SystemTime>, u64)>);

pub(crate) fn read(dirs: &[PathBuf]) -> FileState {
    let mut seen = Vec::new();
    for dir in dirs {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let (modified, len) = entry.metadata().map_or((None, 0), |metadata| {
                (metadata.modified().ok(), metadata.len())
            });
            seen.push((entry.path(), modified, len));
        }
    }
    seen.sort_unstable();
    FileState(seen)
}
