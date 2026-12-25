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

fn fts_command(db: &Connection, table: &str, command: &str, value: i64) -> Result<()> {
    db.execute(
        &format!("INSERT INTO {table}({table}, rank) VALUES(?1, ?2)"),
        params![command, value],
    )
    .map(drop)
}

/// How far the removal of deleted terms from an FTS5 index is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FtsErase {
    /// Nothing has run yet.
    Start,
    /// Segments are being merged within their levels.
    Settle,
    /// All segments are being merged into the oldest one.
    Merge,
    /// No deleted term is left.
    Done,
}

/// Pages one step merges, and the largest index that is built again instead.
const MERGE_PAGES: i64 = 256;

/// One short transaction that removes what earlier deletions left in an FTS5
/// index; returns the phase of the next one.
pub fn fts_erase_step(
    db: &mut Connection,
    table: &'static str,
    phase: FtsErase,
) -> Result<FtsErase> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut phase = phase;
    if phase == FtsErase::Start {
        touch(&tx, table)?;
        phase = FtsErase::Settle;
    }
    // Settle leaves at most one segment per level.
    if matches!(phase, FtsErase::Settle | FtsErase::Merge) && !merged(&tx, table)? {
        phase = if phase == FtsErase::Merge {
            FtsErase::Done
        } else if at_most_one_merge(&tx, table)? {
            // Such an index may consist of one-page segments only, which the
            // touch does not separate by level, and is cheap to build again.
            tx.execute(
                &format!("INSERT INTO {table}({table}) VALUES('rebuild')"),
                [],
            )?;
            FtsErase::Done
        } else {
            // A negative merge puts all segments into the oldest one only when
            // they are on different levels; else deletion markers stay with
            // their words. A segment larger than one page is never moved to the
            // level of the new one, so the touch makes that so.
            touch(&tx, table)?;
            fts_command(&tx, table, "merge", -MERGE_PAGES)?;
            FtsErase::Merge
        };
    }
    tx.commit()?;
    Ok(phase)
}

/// Continues the merge of the index; false when there was nothing to do.
fn merged(db: &Connection, table: &str) -> Result<bool> {
    // With `usermerge` 2 a merge does nothing only when none is left.
    let usermerge = fts_setting(db, table, "usermerge")?.unwrap_or(4);
    fts_command(db, table, "usermerge", 2)?;
    let changes = || db.query_row("SELECT total_changes()", [], |row| row.get::<_, i64>(0));
    let before = changes()?;
    fts_command(db, table, "merge", MERGE_PAGES)?;
    let worked = changes()? - before >= 2;
    fts_command(db, table, "usermerge", usermerge)?;
    Ok(worked)
}

fn at_most_one_merge(db: &Connection, table: &str) -> Result<bool> {
    let pages: i64 = db.query_row(
        &format!("SELECT count(*) FROM (SELECT 1 FROM {table}_data LIMIT ?1)"),
        [MERGE_PAGES + 1],
        |row| row.get(0),
    )?;
    Ok(pages <= MERGE_PAGES)
}

/// Adds and deletes one row, so that the index gets a new smallest segment.
fn touch(db: &Connection, table: &str) -> Result<()> {
    let column: String = db.query_row(
        "SELECT name FROM pragma_table_info(?1) LIMIT 1",
        [table],
        |row| row.get(0),
    )?;
    db.execute(&format!("INSERT INTO {table}({column}) VALUES('x')"), [])?;
    let row = db.last_insert_rowid();
    db.execute(&format!("DELETE FROM {table} WHERE rowid=?1"), [row])?;
    Ok(())
}
