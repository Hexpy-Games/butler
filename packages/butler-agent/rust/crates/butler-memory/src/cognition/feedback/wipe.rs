use std::{fs, io, path::Path};

use super::files::{failed, scope_key};
use crate::cognition::{CognitionPathEnvironment, CognitionResult, ensure_data_authority};

/// Deletes learned feedback: everything when `project` is None, else that project's lessons and work records.
pub fn wipe_feedback(
    data_root: &Path,
    paths: &CognitionPathEnvironment,
    project: Option<&str>,
) -> CognitionResult<()> {
    let set_aside = wipe_set_aside(data_root, paths);
    let remove_feedback = || {
        let root = paths.feedback_root(data_root);
        ensure_data_authority(data_root, &[&root])?;
        let removed = if let Some(id) = project {
            let Some(scope) = scope_key(Some(id)) else {
                return Ok(());
            };
            let lesson = root.join("lessons").join(format!("{scope}.json"));
            let work = root.join("work").join(scope);
            ensure_data_authority(data_root, &[&lesson, &work])?;
            let lesson = match fs::remove_file(lesson) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                result => result,
            };
            let work = fs::remove_dir_all(work);
            lesson.map_err(failed)?;
            work
        } else {
            fs::remove_dir_all(root)
        };
        match removed {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result.map_err(failed),
        }
    };
    set_aside.and(remove_feedback())
}

/// Removes the unreadable files kept by either memory store.
pub fn wipe_set_aside(data_root: &Path, paths: &CognitionPathEnvironment) -> CognitionResult<()> {
    let mut result = Ok(());
    for root in [paths.feedback_root(data_root), paths.memory_root(data_root)] {
        let path = root.join(crate::cognition::sealed::SET_ASIDE);
        let removed = ensure_data_authority(data_root, &[&path]).and_then(|()| {
            match fs::remove_dir_all(path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                result => result.map_err(failed),
            }
        });
        result = result.and(removed);
    }
    result
}
