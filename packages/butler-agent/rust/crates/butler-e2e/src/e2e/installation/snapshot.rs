//! Read-only copies owned by the harness, shared across test processes.
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use butler_platform::{
    command_sandbox::FixtureInstallation,
    secure_fs::{self, FileMode},
};
use sha2::{Digest, Sha256};

use super::super::{HarnessError, binary, harness_error};
use super::{Access, SHARED};

static SOURCES: OnceLock<Result<Sources, String>> = OnceLock::new();

struct Sources {
    entries: Vec<(PathBuf, PathBuf)>,
    cache: PathBuf,
    binary: PathBuf,
    key: String,
}

/// Holds the publication lock until the scenario links or reader lock are in place.
pub struct Snapshot {
    path: PathBuf,
    lock: File,
}

impl Snapshot {
    pub fn install(&self, target: &Path) -> io::Result<()> {
        super::link_tree(&self.path, target)
    }

    pub(crate) fn share(self) -> io::Result<(PathBuf, PathBuf, PathBuf, File)> {
        let root = fs::canonicalize(&self.path)?;
        let reader = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(root.with_extension("lock"))?;
        reader.lock_shared()?;
        drop(self.lock);
        let resources = root.join("resources");
        let binary = root
            .join("bin")
            .join(format!("butler-agent{}", std::env::consts::EXE_SUFFIX));
        Ok((root, resources, binary, reader))
    }
}

/// Scan source metadata once per process. Across nextest processes, only the
/// publisher copies bytes; every other process reuses the atomic directory.
pub fn prepare() -> Result<Snapshot, HarnessError> {
    if !SHARED {
        binary::agent_binary()?;
    }
    let sources = sources()?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(sources.cache.join("publish.lock"))?;
    lock.lock()?;
    let path = sources.cache.join(&sources.key);
    if !path.is_dir() {
        publish(sources, &path)?;
    }
    // Seal the root last so another publisher can finish interrupted publication.
    if SHARED && !fs::metadata(&path)?.permissions().readonly() {
        let marker = path.with_extension("fixtures");
        let binary = path
            .join("bin")
            .join(format!("butler-agent{}", std::env::consts::EXE_SUFFIX));
        if !marker.is_file() && binary::require_fixtures(&fs::canonicalize(binary)?).is_ok() {
            fs::write(marker, [])?;
        }
        seal_directories(&path)?;
    }
    sweep_stale(&sources.cache, Some(&path))?;
    sweep_orphans(&sources.cache);
    Ok(Snapshot { path, lock })
}

/// The per-target cache folder, created if missing.
pub(crate) fn cache_dir() -> Result<PathBuf, HarnessError> {
    Ok(sources()?.cache.clone())
}

/// The inputs, located once per process. Their cache folder records the source
/// binary, so that another target's orphan sweep keeps it.
fn sources() -> Result<&'static Sources, HarnessError> {
    let sources = SOURCES
        .get_or_init(|| Sources::locate().map_err(|error| error.to_string()))
        .as_ref()
        .map_err(harness_error)?;
    fs::create_dir_all(&sources.cache)?;
    fs::write(
        sources.cache.join("source"),
        sources.binary.as_os_str().as_encoded_bytes(),
    )?;
    Ok(sources)
}

/// Collect unused snapshots and staging directories left by interrupted publishers.
fn sweep_stale(cache: &Path, current: Option<&Path>) -> io::Result<bool> {
    let mut all_removed = true;
    for entry in fs::read_dir(cache)? {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type()?.is_dir() || current == Some(&path) {
            continue;
        }
        if SHARED {
            let lock_path = path.with_extension("lock");
            let lock = OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&lock_path)?;
            if lock.try_lock().is_err() {
                all_removed = false;
                continue;
            }
            let marker = path.with_extension("fixtures");
            if marker.is_file() {
                fs::remove_file(marker)?;
            }
            remove_snapshot(&path)?;
            fs::remove_file(lock_path)?;
        } else {
            remove_snapshot(&path)?;
        }
    }
    Ok(all_removed)
}

fn seal_directories(path: &Path) -> io::Result<()> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            seal_directories(&entry.path())?;
        }
    }
    secure_fs::set_file_mode(path, FileMode::READ_ONLY_DIRECTORY)
        .ok_or_else(|| io::Error::other("snapshot directory modes unavailable"))?
}

fn remove_snapshot(path: &Path) -> io::Result<()> {
    if SHARED {
        secure_fs::remove_tree(path)
    } else {
        FixtureInstallation::remove_sandbox(path)
    }
}

impl Sources {
    fn locate() -> Result<Self, HarnessError> {
        let source = binary::located_binary()?;
        let binary = fs::canonicalize(&source)?;
        let resources = fs::canonicalize(binary::resource_source())?;
        let mut namespace = Sha256::new();
        namespace.update(binary.as_os_str().as_encoded_bytes());
        namespace.update([0]);
        namespace.update(resources.as_os_str().as_encoded_bytes());
        let mut entries = vec![(
            binary.clone(),
            Path::new("bin").join(format!("butler-agent{}", std::env::consts::EXE_SUFFIX)),
        )];
        if let Some(helper) = FixtureInstallation::command_helper() {
            entries.push((source.with_file_name(helper), Path::new("bin").join(helper)));
        }
        collect(&resources, Path::new("resources"), &mut entries)?;
        entries.sort_by(|a, b| a.1.cmp(&b.1));
        let key = identity(&entries)?;
        Ok(Self {
            entries,
            cache: std::env::temp_dir()
                .join("butler-e2e/snapshots")
                .join(format!("{:x}", namespace.finalize())),
            binary,
            key,
        })
    }
}

/// Retain namespaces while their recorded source binary still exists.
fn sweep_orphans(cache: &Path) {
    let Some(parent) = cache.parent() else { return };
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path == cache || !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let source = fs::read(path.join("source"))
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .map(PathBuf::from);
        if source.as_ref().is_some_and(|source| source.exists()) {
            continue;
        }
        let Ok(lock) = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.join("publish.lock"))
        else {
            continue;
        };
        if lock.try_lock().is_err() {
            continue;
        }
        if !SHARED || sweep_stale(&path, None).unwrap_or(false) {
            let _ = remove_snapshot(&path);
        }
    }
}

fn collect(
    source: &Path,
    relative: &Path,
    entries: &mut Vec<(PathBuf, PathBuf)>,
) -> io::Result<()> {
    entries.push((source.to_owned(), relative.to_owned()));
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let relative = relative.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            collect(&entry.path(), &relative, entries)?;
        } else if entry.file_type()?.is_file() {
            entries.push((entry.path(), relative));
        }
    }
    Ok(())
}

fn identity(entries: &[(PathBuf, PathBuf)]) -> io::Result<String> {
    let mut hash = Sha256::new();
    for (source, relative) in entries {
        let metadata = fs::metadata(source)?;
        // Cargo re-copies the uplifted binary on every build, changing inode and ctime but not mtime or content.
        let modified = metadata
            .modified()?
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        hash.update(relative.as_os_str().as_encoded_bytes());
        hash.update([0]);
        hash.update(format!(
            "{}:{modified}:{:?}\n",
            metadata.len(),
            metadata.permissions(),
        ));
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn publish(sources: &Sources, target: &Path) -> io::Result<()> {
    let staging = sources
        .cache
        .join(format!(".staging-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&staging)?;
    let result = (|| {
        for (source, relative) in &sources.entries {
            let destination = staging.join(relative);
            if source.is_dir() {
                fs::create_dir_all(destination)?;
            } else {
                fs::create_dir_all(
                    destination
                        .parent()
                        .ok_or_else(|| io::Error::other("no parent"))?,
                )?;
                super::install(source, &destination, Access::Immutable)?;
            }
        }
        let index = staging.join("resources/app-client/dist/index.html");
        if !index.exists() {
            fs::create_dir_all(
                index
                    .parent()
                    .ok_or_else(|| io::Error::other("no index parent"))?,
            )?;
            fs::write(&index, "<!doctype html><title>e2e</title>")?;
            let mut permissions = fs::metadata(&index)?.permissions();
            permissions.set_readonly(true);
            fs::set_permissions(index, permissions)?;
        }
        // Reject a source build that changed while its snapshot was copied.
        if identity(&sources.entries)? != sources.key {
            return Err(io::Error::other(
                "installation sources changed during snapshot publication",
            ));
        }
        fs::rename(&staging, target)
    })();
    if result.is_err() {
        let _ = remove_snapshot(&staging);
    }
    result
}
