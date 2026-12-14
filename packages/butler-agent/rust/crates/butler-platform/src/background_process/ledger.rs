//! Running background command groups, so the next start can reap the ones a
//! crash left behind. Windows needs none: the containment job is killed when
//! its last handle closes.
use std::{io, path::Path};

const FILE: &str = "state/background-commands.json";

/// Record a running group leader with its start time.
pub fn record(data: &Path, pid: u32, pgid: u32, start_time: i64) -> io::Result<()> {
    #[cfg(unix)]
    return unix::update(data, |entries| {
        entries.push(unix::Entry {
            pid,
            pgid,
            start_time,
        });
    });
    #[cfg(not(unix))]
    {
        let _ = (data, pid, pgid, start_time);
        Ok(())
    }
}

/// Forget a group that has ended.
pub fn remove(data: &Path, pid: u32) -> io::Result<()> {
    #[cfg(unix)]
    return unix::update(data, |entries| entries.retain(|entry| entry.pid != pid));
    #[cfg(not(unix))]
    {
        let _ = (data, pid);
        Ok(())
    }
}

/// KILL every recorded group whose leader still has its recorded start time,
/// then clear the ledger.
pub fn reap_all(data: &Path) -> io::Result<()> {
    #[cfg(unix)]
    return unix::update(data, |entries| {
        for entry in entries.drain(..) {
            if crate::instance::process_started_at_ms(entry.pid) == Some(entry.start_time) {
                let _ = crate::process_control::signal_group(
                    entry.pgid,
                    crate::process_control::GroupSignal::Kill,
                );
            }
        }
    });
    #[cfg(not(unix))]
    {
        let _ = data;
        Ok(())
    }
}

#[cfg(unix)]
mod unix {
    use std::{io, path::Path, sync::Mutex};

    static LOCK: Mutex<()> = Mutex::new(());

    #[derive(serde::Serialize, serde::Deserialize)]
    pub(super) struct Entry {
        pub pid: u32,
        pub pgid: u32,
        pub start_time: i64,
    }

    pub(super) fn update(data: &Path, change: impl FnOnce(&mut Vec<Entry>)) -> io::Result<()> {
        let _guard = LOCK
            .lock()
            .map_err(|_| io::Error::other("ledger lock poisoned"))?;
        let path = data.join(super::FILE);
        let mut entries: Vec<Entry> = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        change(&mut entries);
        if entries.is_empty() {
            return match std::fs::remove_file(&path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        }
        if let Some(parent) = path.parent() {
            crate::secure_fs::create_private_dir_all(parent)?;
        }
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, serde_json::to_vec(&entries)?)?;
        crate::secure_fs::rename(&temporary, &path)
    }
}
