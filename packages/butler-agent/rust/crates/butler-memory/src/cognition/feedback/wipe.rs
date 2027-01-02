use std::{fs, io, path::Path};

use super::files::{failed, scope_key};
use crate::cognition::{CognitionPathEnvironment, CognitionResult, ensure_data_authority};

/// Deletes learned feedback: everything when `project` is None, else that project's lessons and work records.
pub fn wipe_feedback(
    data_root: &Path,
    paths: &CognitionPathEnvironment,
    project: Option<&str>,
) -> CognitionResult<()> {
    let mut result = wipe_set_aside(data_root, paths);
    let root = paths.feedback_root(data_root);
    if let Err(error) = ensure_data_authority(data_root, &[&root]) {
        return result.and(Err(error));
    }
    let lessons = root.join("lessons");
    let work = root.join("work");
    let paths = if let Some(id) = project {
        let Some(scope) = scope_key(Some(id)) else {
            return result;
        };
        vec![lessons.join(format!("{scope}.json")), work.join(scope)]
    } else {
        vec![lessons, work, root]
    };
    for path in paths {
        result = result.and(remove_path(data_root, &path));
    }
    result
}

/// Removes the unreadable files kept by either memory store.
pub fn wipe_set_aside(data_root: &Path, paths: &CognitionPathEnvironment) -> CognitionResult<()> {
    let mut result = Ok(());
    for root in [paths.feedback_root(data_root), paths.memory_root(data_root)] {
        let path = root.join(crate::cognition::sealed::SET_ASIDE);
        result = result.and(remove_path(data_root, &path));
    }
    result
}

fn remove_path(data_root: &Path, path: &Path) -> CognitionResult<()> {
    ensure_data_authority(data_root, &[path])?;
    for parent in path
        .ancestors()
        .skip(1)
        .take_while(|parent| *parent != data_root)
    {
        if fs::symlink_metadata(parent).is_ok_and(|metadata| metadata.is_symlink()) {
            return Err(failed(io::Error::other("Linked feedback directory")));
        }
    }
    let removed = fs::symlink_metadata(path).and_then(|metadata| {
        if metadata.is_dir() {
            fs::remove_dir_all(path)
        } else if metadata.is_symlink() {
            butler_platform::secure_fs::unlink(path)
        } else {
            fs::remove_file(path)
        }
    });
    match removed {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result.map_err(failed),
    }
}
