//! Bounded postmortems, serialized across nextest processes.
use fs4::FileExt as _;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub const FAILURE_LIMIT: usize = 5;

pub(super) struct Directory {
    pub path: PathBuf,
    pub success: Arc<AtomicBool>,
    pub owner_lock: Option<File>,
}

impl Drop for Directory {
    fn drop(&mut self) {
        let Some(base) = self.path.parent() else {
            return;
        };
        let _lock = match lock(base) {
            Ok(lock) => lock,
            Err(error) => {
                eprintln!("E2E retention lock failed: {}: {error}", base.display());
                return;
            }
        };
        drop(self.owner_lock.take());
        if self.success.load(Ordering::Relaxed) && !std::thread::panicking() {
            if let Err(error) = remove_sandbox(&self.path) {
                eprintln!(
                    "E2E sandbox cleanup failed: {}: {error}",
                    self.path.display()
                );
            }
            return;
        }
        if let Err(error) = retain(&self.path) {
            eprintln!(
                "E2E failure retention failed: {}: {error}",
                self.path.display()
            );
            // Never leave an unbounded sandbox when retention fails.
            let _ = remove_sandbox(&self.path);
        }
    }
}

pub(super) fn lock(base: &Path) -> io::Result<File> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(base.join("retention.lock"))?;
    lock.lock()?;
    Ok(lock)
}

pub(super) fn sweep(base: &Path) {
    let entries = match fs::read_dir(base) {
        Ok(entries) => entries,
        Err(error) => {
            eprintln!("E2E sandbox sweep failed: {}: {error}", base.display());
            return;
        }
    };
    for entry in entries {
        let result = (|| {
            let entry = entry?;
            if entry.file_name() == "failures"
                || entry.file_name() == "snapshots"
                || !entry.file_type()?.is_dir()
            {
                return Ok(());
            }
            let path = entry.path();
            let owner_lock = match OpenOptions::new()
                .write(true)
                .open(path.join(".owner.lock"))
            {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(error) => return Err(error),
            };
            match owner_lock.try_lock_exclusive() {
                Ok(()) => {
                    drop(owner_lock);
                    retain(&path)
                }
                Err(error)
                    if error.raw_os_error() == fs4::lock_contended_error().raw_os_error() =>
                {
                    Ok(())
                }
                Err(error) => Err(error),
            }
        })();
        if let Err(error) = result {
            eprintln!("E2E sandbox sweep failed: {}: {error}", base.display());
        }
    }
}

fn retain(path: &Path) -> io::Result<()> {
    let base = path
        .parent()
        .ok_or_else(|| io::Error::other("no sandbox parent"))?;
    let failures = base.join("failures");
    fs::create_dir_all(&failures)?;
    // Prune before publishing, so even simultaneous failures never exceed N.
    let mut previous = fs::read_dir(&failures)?.collect::<Result<Vec<_>, _>>()?;
    previous.sort_by_key(fs::DirEntry::file_name);
    let remove = previous.len().saturating_sub(FAILURE_LIMIT - 1);
    for entry in previous.into_iter().take(remove) {
        remove_sandbox(&entry.path())?;
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(std::io::Error::other)?
        .as_nanos();
    let name = path
        .file_name()
        .ok_or_else(|| std::io::Error::other("no sandbox name"))?;
    let kept = failures.join(format!("{stamp:039}-{}", name.to_string_lossy()));
    for dir in [path.join("install"), path.join("data/cache/models")] {
        if let Err(error) = fs::remove_dir_all(&dir)
            && error.kind() != io::ErrorKind::NotFound
        {
            eprintln!("E2E failure cleanup failed: {}: {error}", dir.display());
        }
    }
    fs::rename(path, &kept)?;
    eprintln!(
        "E2E failure: kept {} (last {FAILURE_LIMIT} failures)",
        kept.display()
    );
    Ok(())
}

fn remove_sandbox(path: &std::path::Path) -> std::io::Result<()> {
    butler_platform::plugin_files::remove(&path.join("data/plugins/store"))?;
    butler_platform::command_sandbox::FixtureInstallation::remove_sandbox(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    // test-category: race
    #[test]
    fn sweep_retains_only_unlocked_sandboxes() {
        let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let a = base.join("a");
        let b = base.join("b");
        let c = base.join("c");
        for dir in [&a, &b, &c] {
            fs::create_dir_all(dir).unwrap();
        }
        let live = File::create_new(a.join(".owner.lock")).unwrap();
        live.lock_exclusive().unwrap();
        drop(File::create_new(b.join(".owner.lock")).unwrap());

        let retention_lock = lock(&base).unwrap();
        sweep(&base);
        assert!(a.join(".owner.lock").is_file());
        assert!(!b.exists());
        assert!(c.is_dir());
        assert!(!c.join(".owner.lock").exists());
        drop(retention_lock);
        drop(live);
        fs::remove_dir_all(&base).unwrap();
    }

    // test-category: pure-logic
    #[test]
    fn retain_keeps_logs_and_removes_install_and_models() {
        let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let dir = base.join("sandbox");
        for subdir in ["install", "data/cache/models", "logs"] {
            fs::create_dir_all(dir.join(subdir)).unwrap();
        }
        fs::write(dir.join("data/cache/models/x"), b"model").unwrap();
        fs::write(dir.join("logs/a.log"), b"log").unwrap();

        let retention_lock = lock(&base).unwrap();
        retain(&dir).unwrap();
        let archived = fs::read_dir(base.join("failures"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert!(archived.join("logs/a.log").is_file());
        assert!(!archived.join("install").exists());
        assert!(!archived.join("data/cache/models").exists());
        drop(retention_lock);
        fs::remove_dir_all(&base).unwrap();
    }
}
