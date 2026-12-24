//! Settings under which deleted content does not stay readable in database files.
use std::{future::Future, time::Duration};

use rusqlite::{Connection, OptionalExtension, Result, TransactionBehavior, params};

/// Runs `work` with `secure_delete` on and restores the previous setting, also
/// when `work` fails.
pub fn secure_delete<T, E>(
    db: &mut Connection,
    error: fn(rusqlite::Error) -> E,
    work: impl FnOnce(&mut Connection) -> std::result::Result<T, E>,
) -> std::result::Result<T, E> {
    let previous: i64 = db
        .pragma_query_value(None, "secure_delete", |row| row.get(0))
        .map_err(error)?;
    db.pragma_update(None, "secure_delete", 1).map_err(error)?;
    let result = work(db);
    let restored = db.pragma_update(None, "secure_delete", previous);
    let value = result?;
    restored.map_err(error)?;
    Ok(value)
}

/// Copies the WAL into the database and empties it. Never waits: while another
/// connection still reads the WAL, it stays and this returns false.
pub fn truncate_wal(db: &Connection) -> Result<bool> {
    let timeout: i64 = db.pragma_query_value(None, "busy_timeout", |row| row.get(0))?;
    db.pragma_update(None, "busy_timeout", 0)?;
    // A busy checkpoint is a row, not an error.
    let checkpoint = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| {
        row.get::<_, i64>(0)
    });
    let restored = db.pragma_update(None, "busy_timeout", timeout);
    let busy = checkpoint?;
    restored.map(|()| busy == 0)
}

/// Repeats a [`truncate_wal`] call with pauses while the WAL is in use; false
/// when it was left for a later checkpoint.
pub async fn retry_truncate_wal<E, F: Future<Output = std::result::Result<bool, E>>>(
    mut attempt: impl FnMut() -> F,
) -> std::result::Result<bool, E> {
    for tries in 0..10 {
        if tries > 0 {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        if attempt().await? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn fts_setting(db: &Connection, table: &str, key: &str) -> Result<Option<i64>> {
    db.query_row(
        &format!("SELECT v FROM {table}_config WHERE k=?1"),
        [key],
        |row| row.get(0),
    )
    .optional()
}

/// Whether the FTS5 table removes deleted terms from its index.
pub fn fts_secure_delete_enabled(db: &Connection, table: &str) -> Result<bool> {
    Ok(fts_setting(db, table, "secure-delete")? == Some(1))
}

fn fts_command(db: &Connection, table: &str, command: &str, value: i64) -> Result<()> {
    db.execute(
        &format!("INSERT INTO {table}({table}, rank) VALUES(?1, ?2)"),
        params![command, value],
    )
    .map(drop)
}

/// One short transaction that removes what earlier deletions left in an FTS5
/// index; true once nothing is left, which also turns `secure-delete` on. The
/// option is set nowhere else: it marks an index that was cleaned. `start` is
/// for the first step of a run.
pub fn fts_erase_step(db: &mut Connection, table: &'static str, start: bool) -> Result<bool> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if fts_secure_delete_enabled(&tx, table)? {
        return Ok(true);
    }
    let done = if start {
        // A negative count puts every segment into one merge. It never ends a
        // run: it also does nothing while an earlier merge is unfinished.
        fts_command(&tx, table, "merge", -256)?;
        false
    } else {
        // A positive count continues that merge and ignores what was written
        // since. With `usermerge` 2 it does nothing only when none is left.
        let usermerge = fts_setting(&tx, table, "usermerge")?.unwrap_or(4);
        fts_command(&tx, table, "usermerge", 2)?;
        let changes = |db: &Connection| -> Result<i64> {
            db.query_row("SELECT total_changes()", [], |row| row.get(0))
        };
        let before = changes(&tx)?;
        fts_command(&tx, table, "merge", 256)?;
        let done = changes(&tx)? - before < 2;
        fts_command(&tx, table, "usermerge", usermerge)?;
        done
    };
    if done {
        fts_command(&tx, table, "secure-delete", 1)?;
    }
    tx.commit()?;
    Ok(done)
}
