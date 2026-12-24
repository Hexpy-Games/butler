//! Settings under which deleted content does not stay readable in database files.
use rusqlite::{Connection, OptionalExtension, Result};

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
/// connection still reads the WAL, it stays for a later checkpoint.
pub fn truncate_wal(db: &Connection) -> Result<()> {
    let timeout: i64 = db.pragma_query_value(None, "busy_timeout", |row| row.get(0))?;
    db.pragma_update(None, "busy_timeout", 0)?;
    // A busy checkpoint is a row, not an error.
    let checkpoint = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    let restored = db.pragma_update(None, "busy_timeout", timeout);
    checkpoint.and(restored)
}

/// Makes an FTS5 table remove deleted terms from its index. Writes only when
/// the table does not do so yet.
pub fn fts_secure_delete(db: &Connection, table: &'static str) -> Result<()> {
    let enabled: Option<i64> = db
        .query_row(
            &format!("SELECT v FROM {table}_config WHERE k='secure-delete'"),
            [],
            |row| row.get(0),
        )
        .optional()?;
    if enabled != Some(1) {
        db.execute(
            &format!("INSERT INTO {table}({table}, rank) VALUES('secure-delete', 1)"),
            [],
        )?;
    }
    Ok(())
}
