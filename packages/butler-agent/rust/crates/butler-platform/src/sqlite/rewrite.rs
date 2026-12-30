//! The one-time rewrite of a database whose freed pages may keep deleted text.
use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

use rusqlite::{Connection, Error, OpenFlags, Result, config::DbConfig, ffi};
use tokio_util::sync::CancellationToken;

/// `application_id` of a file that was rewritten after every writer began to overwrite what it deletes.
const REWRITTEN: i32 = 0x4275_5257;

/// Checks whether the database carries the rewrite marker.
pub fn is_rewritten(db: &Connection) -> Result<bool> {
    db.pragma_query_value(None, "application_id", |row| row.get::<_, i32>(0))
        .map(|id| id == REWRITTEN)
}

/// Records that the database was rewritten.
pub fn mark_rewritten(db: &Connection) -> Result<()> {
    db.pragma_update(None, "application_id", REWRITTEN)
}

/// Rewrites and marks the file without its freed pages, then returns its path.
/// Needs twice the file size free beside it for the log and one file size free in SQLite's temp folder.
/// Other writes wait during the rewrite. Cancellation leaves the file as it was.
pub fn rewrite(
    path: impl AsRef<Path>,
    free_bytes: fn(&Path) -> io::Result<u64>,
    stop: &CancellationToken,
) -> Result<PathBuf> {
    if stop.is_cancelled() {
        return Err(interrupted());
    }
    let path = path.as_ref();
    let parent = path.parent().unwrap_or(Path::new("."));
    let size = std::fs::metadata(path)
        .map_err(|error| Error::ToSqlConversionFailure(Box::new(error)))?
        .len();
    if free_bytes(parent).map_err(|error| Error::ToSqlConversionFailure(Box::new(error)))?
        < size.saturating_mul(2)
        || free_bytes(&temp_folder())
            .map_err(|error| Error::ToSqlConversionFailure(Box::new(error)))?
            < size
    {
        return Err(Error::SqliteFailure(
            ffi::Error::new(ffi::SQLITE_FULL),
            Some("Too little space to rewrite the file".into()),
        ));
    }

    // The caller may keep temporary data in memory. The copy must stay on disk.
    let db = super::open(path)?;
    db.busy_timeout(Duration::from_secs(5))?;
    // Copy the log back explicitly.
    db.pragma_update(None, "wal_autocheckpoint", 0)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
    let stop = stop.clone();
    db.progress_handler(
        1000,
        Some(move || {
            let _ = crate::secure_fs::hold_point("storage_rewrite", || stop.is_cancelled());
            stop.is_cancelled()
        }),
    );
    let result = db.execute_batch("VACUUM");
    db.progress_handler(0, None::<fn() -> bool>);
    result?;
    mark_rewritten(&db)?;
    Ok(path.to_owned())
}

fn temp_folder() -> PathBuf {
    #[cfg(windows)]
    return std::env::temp_dir();
    #[cfg(not(windows))]
    ["SQLITE_TMPDIR", "TMPDIR"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .chain([PathBuf::from("/var/tmp"), PathBuf::from("/usr/tmp")])
        .find(|path| path.is_dir())
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

fn interrupted() -> Error {
    Error::SqliteFailure(ffi::Error::new(ffi::SQLITE_INTERRUPT), None)
}

/// Copies the rewrite log into the file. Returns true when the whole log was copied.
pub async fn copy_back(path: PathBuf, stop: &CancellationToken) -> Result<bool> {
    // A reader or the lane's checkpoint can leave the copy incomplete. Emptying the
    // log then can hold up writers without a lane. A later checkpoint finishes it.
    super::retry_truncate_wal(|| copy_back_once(path.clone(), stop)).await
}

async fn copy_back_once(path: PathBuf, stop: &CancellationToken) -> Result<bool> {
    let db = tokio::task::spawn_blocking(move || {
        let db = super::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
        Ok::<_, Error>(db)
    })
    .await
    .map_err(|error| Error::ToSqlConversionFailure(Box::new(error)))??;
    let interrupt = db.get_interrupt_handle();
    let stopped = stop.clone();
    let mut copy = tokio::task::spawn_blocking(move || {
        if stopped.is_cancelled() {
            return Err(interrupted());
        }
        db.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |row| {
            let busy: i64 = row.get(0)?;
            let log: i64 = row.get(1)?;
            let checkpointed: i64 = row.get(2)?;
            Ok(busy == 0 && log == checkpointed)
        })
    });
    tokio::select! {
        result = &mut copy => result,
        () = stop.cancelled() => {
            interrupt.interrupt();
            copy.await
        }
    }
    .map_err(|error| Error::ToSqlConversionFailure(Box::new(error)))?
}
