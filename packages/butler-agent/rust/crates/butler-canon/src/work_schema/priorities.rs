//! Per-project task priority levels.
use rusqlite::Connection;

/// Levels belong to one project; a project without a row has the default levels.
pub(super) fn upgrade(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(include_str!("priorities.sql"))?;
    let has_priority: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('canon_epics') WHERE name='priority')",
        [],
        |r| r.get(0),
    )?;
    if !has_priority {
        db.execute_batch(
            "ALTER TABLE canon_epics ADD COLUMN priority INTEGER CHECK (priority BETWEEN 0 AND 9)",
        )?;
    }
    Ok(())
}
