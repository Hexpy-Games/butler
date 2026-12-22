//! Optional upgrade of existing rows, bounded to 32 per completion-consumer step.
use super::super::db_error;
use crate::cognition::CognitionResult;
use rusqlite::{Connection, OptionalExtension};

pub(super) fn enqueue(db: &Connection) -> CognitionResult<bool> {
    let cursor = db
        .query_row(
            "SELECT value FROM memory_state WHERE key='episode_fts_script_cursor'",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(db_error)?;
    let Some(cursor) = cursor else {
        return Ok(false);
    };
    let ids = {
        let mut statement = db.prepare("SELECT episode_id FROM memory_episode_fts_meta WHERE episode_id>?1 AND episode_id<=(SELECT value FROM memory_state WHERE key='episode_fts_script_end') ORDER BY episode_id LIMIT 32").map_err(db_error)?;
        statement
            .query_map([cursor], |row| row.get::<_, String>(0))
            .map_err(db_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db_error)?
    };
    for id in &ids {
        db.execute(
            "INSERT OR IGNORE INTO memory_episode_fts_pending VALUES(?1)",
            [id],
        )
        .map_err(db_error)?;
    }
    if let Some(last) = ids.last() {
        db.execute(
            "UPDATE memory_state SET value=?1 WHERE key='episode_fts_script_cursor'",
            [last],
        )
        .map_err(db_error)?;
    } else {
        db.execute("DELETE FROM memory_state WHERE key IN ('episode_fts_script_cursor','episode_fts_script_end')", []).map_err(db_error)?;
    }
    Ok(true)
}
