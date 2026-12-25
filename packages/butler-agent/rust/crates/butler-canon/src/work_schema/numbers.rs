//! Per-project task numbers.
use rusqlite::Connection;

/// Numbers are per project, given once in creation order, never reused; rows of an online
/// project are placeholders and are numbered by the server. Runs on every start, so rows
/// written by an older version are numbered too.
pub(super) fn upgrade(db: &Connection) -> rusqlite::Result<()> {
    let has_number: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('canon_epics') WHERE name='number')",
        [],
        |r| r.get(0),
    )?;
    if !has_number {
        db.execute_batch("ALTER TABLE canon_epics ADD COLUMN number INTEGER CHECK (number > 0)")?;
    }
    db.execute_batch(
        "CREATE UNIQUE INDEX IF NOT EXISTS canon_epics_number ON canon_epics(project_id,number) WHERE number IS NOT NULL;
        CREATE INDEX IF NOT EXISTS canon_epics_unnumbered ON canon_epics(project_id,created_at,id) WHERE number IS NULL;",
    )?;
    let numbered = db.execute(
        "UPDATE canon_epics SET number=next.number FROM (
            SELECT e.id,COALESCE(c.count,0)+ROW_NUMBER() OVER (PARTITION BY e.project_id ORDER BY e.created_at,e.id) AS number
            FROM canon_epics e LEFT JOIN canon_counters c ON c.scope_kind='project' AND c.scope_ref=e.project_id AND c.key='epic_number'
            WHERE e.number IS NULL AND NOT EXISTS(SELECT 1 FROM canon_space_links l WHERE l.project_id=e.project_id AND l.state='linked')
        ) AS next WHERE canon_epics.id=next.id",
        [],
    )?;
    if numbered > 0 {
        db.execute(
            "INSERT INTO canon_counters(scope_kind,scope_ref,key,count)
            SELECT 'project',project_id,'epic_number',MAX(number) FROM canon_epics WHERE number IS NOT NULL GROUP BY project_id
            ON CONFLICT(scope_kind,scope_ref,key) DO UPDATE SET count=MAX(count,excluded.count)",
            [],
        )?;
    }
    Ok(())
}
