use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use butler_platform::secure_fs;

pub(super) struct OutputLeftovers {
    stop: Arc<AtomicBool>,
    removal: Option<tokio::task::JoinHandle<()>>,
}

fn real_folders(data: &Path) -> io::Result<()> {
    drop(secure_fs::open_directory_no_follow(&data.join("sandbox"))?);
    drop(secure_fs::open_directory_no_follow(
        &data.join("sandbox/output-publish"),
    )?);
    Ok(())
}

fn names(data: &Path) -> io::Result<Vec<OsString>> {
    let sandbox = data.join("sandbox");
    let folder = sandbox.join("output-publish");
    for path in [&sandbox, &folder] {
        match std::fs::symlink_metadata(path) {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        }
    }
    real_folders(data)?;
    std::fs::read_dir(folder)?
        .take(1024)
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect()
}

// A late or cancelled shutdown can let a new process remove the old one's copies,
// and a parent folder swapped for a link between the check and removal is not caught.
fn remove(data: &Path, names: &[OsString], stop: &AtomicBool) -> io::Result<()> {
    let folder = data.join("sandbox/output-publish");
    let mut first_error = None;
    for name in names {
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        real_folders(data)?;
        let path = folder.join(name);
        let metadata = match std::fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        if metadata.is_symlink() && !secure_fs::NO_FOLLOW {
            continue;
        }
        if let Err(error) = std::fs::remove_dir_all(path)
            && error.kind() != io::ErrorKind::NotFound
        {
            first_error.get_or_insert(error);
        }
    }
    first_error.map_or(Ok(()), Err)
}

impl OutputLeftovers {
    pub(super) async fn start(data: PathBuf) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let listing_data = data.clone();
        let listing = tokio::task::spawn_blocking(move || names(&listing_data))
            .await
            .map_err(io::Error::other)
            .and_then(|result| result);
        let removal = match listing {
            Ok(names) if !names.is_empty() => {
                let stop = stop.clone();
                Some(tokio::task::spawn_blocking(move || {
                    if let Err(error) = remove(&data, &names, &stop) {
                        butler_core::diagnostic!(
                            "[agent] leftover command outputs not removed in sandbox/output-publish: {:?}",
                            error.kind()
                        );
                    }
                }))
            }
            Ok(_) => None,
            Err(error) => {
                butler_core::diagnostic!(
                    "[agent] leftover command outputs not removed in sandbox/output-publish: {:?}",
                    error.kind()
                );
                None
            }
        };
        Self { stop, removal }
    }

    pub(super) async fn finish(self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(removal) = self.removal {
            let _ = removal.await;
        }
    }
}
