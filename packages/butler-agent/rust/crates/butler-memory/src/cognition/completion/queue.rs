//! The memory sync queue: idempotent appends, reads and removal of processed entries.

use crate::lenient::JsonField;
use butler_platform::sqlite;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::time::Duration;

use rusqlite::ErrorCode;
use serde_json::{Value, json};

use super::TypedMemorySourceNotice;
use super::observation::PublishedObservation;
use crate::cognition::CognitionCode;
use crate::cognition::{CognitionError, CognitionResult};

const LOCK_WAIT: Duration = Duration::from_secs(5);

/// Runs `work` holding the lock of the queue at `path`. A writer holds it for
/// one synced file change, so others wait for it.
fn locked<T>(path: &Path, work: impl FnOnce() -> CognitionResult<T>) -> CognitionResult<T> {
    let db = sqlite::open(path.with_extension("jsonl.coord.sqlite")).map_err(sqlite_error)?;
    db.busy_timeout(LOCK_WAIT).map_err(sqlite_error)?;
    db.execute_batch("BEGIN EXCLUSIVE").map_err(|error| {
        if matches!(error, rusqlite::Error::SqliteFailure(inner, _) if inner.code == ErrorCode::DatabaseBusy || inner.code == ErrorCode::DatabaseLocked) {
            CognitionError::new(CognitionCode::MemoryQueueBusy, "memory_queue_busy")
        } else {
            sqlite_error(error)
        }
    })?;
    let result = work();
    if result.is_ok() {
        db.execute_batch("COMMIT").map_err(sqlite_error)?;
    } else {
        let _ = db.execute_batch("ROLLBACK");
    }
    result
}

pub(super) fn append(
    root: &Path,
    observation: &PublishedObservation,
    created_at: &str,
) -> CognitionResult<()> {
    let request = json!({
        "schema_version": "butler.memory-sync-request.v3",
        "job_id": observation.job_id,
        "source": {
            "kind": "conversation_turn",
            "session_id": observation.session_id,
            "turn_id": observation.turn_id,
            "outcome_generation": observation.generation,
        },
        "created_at": created_at,
    });
    append_idempotent(root, &observation.job_id, &request.to_string())
}

pub(super) fn append_typed(
    root: &Path,
    notice: &TypedMemorySourceNotice,
    created_at: &str,
) -> CognitionResult<String> {
    let job_id = notice.job_id()?;
    let source = notice.source_json()?;
    let entry = format!(
        "{{\"schema_version\":\"butler.memory-sync-request.v3\",\"job_id\":{},\"source\":{},\"created_at\":{}}}",
        json_string(&job_id)?,
        source,
        json_string(created_at)?,
    );
    append_idempotent(root, &job_id, &entry)?;
    Ok(job_id)
}

fn append_idempotent(root: &Path, job_id: &str, entry: &str) -> CognitionResult<()> {
    let parent = root.join("queue");
    let path = parent.join("sync.jsonl");
    fs::create_dir_all(&parent).map_err(io_error)?;
    locked(&path, || {
        if queued(&path, job_id)? {
            return Ok(());
        }
        let existed = path.exists();
        let mut file = butler_platform::secure_fs::append_private(&path).map_err(io_error)?;
        write_entry(&mut file, entry).map_err(io_error)?;
        file.sync_all().map_err(io_error)?;
        if !existed {
            butler_platform::secure_fs::sync_path(&parent).map_err(io_error)?;
        }
        Ok(())
    })
}

fn json_string(value: &str) -> CognitionResult<String> {
    butler_core::json::stringify(&Value::String(value.to_owned())).map_err(|error| {
        CognitionError::new(CognitionCode::MemoryQueueInvalidJson, error.to_string())
            .with_source(error)
    })
}

fn queued(path: &Path, id: &str) -> CognitionResult<bool> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(io_error(error)),
    };
    for line in BufReader::new(file).lines() {
        let line = line.map_err(io_error)?;
        if line.is_empty() {
            continue;
        }
        let entry: Value = serde_json::from_str(&line).map_err(|error| {
            CognitionError::new(CognitionCode::MemoryQueueInvalidJson, error.to_string())
                .with_source(error)
        })?;
        if entry.field("job_id") == id {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn peek(root: &Path) -> CognitionResult<Option<Value>> {
    let path = root.join("queue/sync.jsonl");
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_error(error)),
    };
    for line in BufReader::new(file).lines() {
        let line = line.map_err(io_error)?;
        if !line.is_empty() {
            return serde_json::from_str(&line).map(Some).map_err(|e| {
                CognitionError::new(CognitionCode::MemoryQueueInvalidJson, e.to_string())
                    .with_source(e)
            });
        }
    }
    Ok(None)
}

/// Acknowledge only the source job actually processed. A crash before rename
/// leaves the original queue intact; replayed registration is idempotent.
pub(super) fn ack(root: &Path, expected: &str) -> CognitionResult<bool> {
    let path = root.join("queue/sync.jsonl");
    locked(&path, || rewrite_without(&path, expected))
}

fn rewrite_without(path: &Path, expected: &str) -> CognitionResult<bool> {
    let original = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(io_error(error)),
    };
    let temporary = path.with_extension(format!(
        "jsonl.{}.{}.tmp",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    let result = (|| {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        butler_platform::secure_fs::owner_only(&mut options);
        let mut output = options.open(&temporary).map_err(io_error)?;
        let mut removed = false;
        for line in BufReader::new(original).lines() {
            let line = line.map_err(io_error)?;
            let value: Value = serde_json::from_str(&line).map_err(|e| {
                CognitionError::new(CognitionCode::MemoryQueueInvalidJson, e.to_string())
                    .with_source(e)
            })?;
            if !removed && value.field("job_id") == expected {
                removed = true;
                continue;
            }
            output.write_all(line.as_bytes()).map_err(io_error)?;
            output.write_all(b"\n").map_err(io_error)?;
        }
        if !removed {
            return Ok(false);
        }
        output.sync_all().map_err(io_error)?;
        drop(output);
        fs::rename(&temporary, path).map_err(io_error)?;
        if let Some(parent) = path.parent() {
            butler_platform::secure_fs::sync_path(parent).map_err(io_error)?;
        }
        Ok(true)
    })();
    let _ = fs::remove_file(temporary);
    result
}

fn io_error(error: std::io::Error) -> CognitionError {
    CognitionError::new(CognitionCode::MemoryQueueIoError, error.to_string()).with_source(error)
}
fn sqlite_error(error: rusqlite::Error) -> CognitionError {
    CognitionError::new(CognitionCode::MemoryQueueSqliteError, error.to_string()).with_source(error)
}

pub(super) fn write_entry(writer: &mut impl Write, entry: &str) -> std::io::Result<()> {
    let mut line = Vec::with_capacity(entry.len() + 1);
    line.extend_from_slice(entry.as_bytes());
    line.push(b'\n');
    writer.write_all(&line)
}
