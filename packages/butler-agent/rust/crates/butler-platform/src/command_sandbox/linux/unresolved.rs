//! Preserve target denials when the final object cannot yet be opened.
use std::{
    collections::VecDeque,
    io,
    os::unix::fs::MetadataExt,
    path::{Component, Path, PathBuf},
};

/// Expand existing aliases, including a dangling final link, and normalize
/// the remaining absolute path. Bound loops as the kernel does.
///
/// With `refuse_locked`, refuse to guess a target behind a user-owned locked
/// directory. On hosts without a mount tier, a command can lock and unlock
/// the user's directories between runs.
pub(in crate::command_sandbox) fn target(path: &Path, refuse_locked: bool) -> io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let mut pending: VecDeque<_> = absolute
        .components()
        .map(|part| part.as_os_str().to_os_string())
        .collect();
    let mut result = PathBuf::new();
    let mut followed = 0;
    while let Some(part) = pending.pop_front() {
        match Path::new(&part).components().next() {
            Some(Component::RootDir) => result.push("/"),
            Some(Component::ParentDir) => {
                result.pop();
            }
            Some(Component::Normal(_)) => {
                result.push(&part);
                if followed < 40 {
                    match std::fs::read_link(&result) {
                        Ok(link) => {
                            followed += 1;
                            result.pop();
                            for part in link.components().rev() {
                                pending.push_front(part.as_os_str().to_os_string());
                            }
                        }
                        Err(error)
                            if refuse_locked && error.kind() == io::ErrorKind::PermissionDenied =>
                        {
                            if let Some(parent) = result.parent()
                                && std::fs::metadata(parent).is_ok_and(|metadata| {
                                    metadata.uid() == nix::unistd::geteuid().as_raw()
                                })
                            {
                                return Err(io::Error::new(
                                    io::ErrorKind::PermissionDenied,
                                    format!(
                                        "a protected path cannot be resolved through locked directory {}; restore its owner's search permission",
                                        parent.display()
                                    ),
                                ));
                            }
                        }
                        Err(_) => {}
                    }
                }
            }
            _ => {}
        }
    }
    Ok(result)
}
