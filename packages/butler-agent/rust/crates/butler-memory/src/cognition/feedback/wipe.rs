use std::{fs, io, path::Path};

use super::files::{failed, scope_key};
use crate::cognition::{CognitionPathEnvironment, CognitionResult, ensure_data_authority};

/// Deletes learned feedback: everything when `project` is None, else that project's lessons and work records.
pub fn wipe_feedback(
    data_root: &Path,
    paths: &CognitionPathEnvironment,
    project: Option<&str>,
) -> CognitionResult<()> {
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
}
