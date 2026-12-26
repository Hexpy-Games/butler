//! Whether a deletion is unfinished, asked while the App does not run.
use std::path::Path;

use butler_platform::sqlite;
use rusqlite::{Connection, OpenFlags};

use crate::gateway::{
    GatewayApplicationError,
    application::{app_error, storage::AppStorageError},
};

/// True while the App database holds a delete receipt that is not purged, of a
/// chat that does not exist again. A missing database or table holds none.
/// Blocks.
pub fn unpurged_deletion(path: &Path) -> Result<bool, GatewayApplicationError> {
    if !path
        .try_exists()
        .map_err(GatewayApplicationError::internal_from)?
    {
        return Ok(false);
    }
    let db = sqlite::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(GatewayApplicationError::internal_from)?;
    query(&db).map_err(|error| app_error(AppStorageError::sqlite(error)))
}

fn query(db: &Connection) -> rusqlite::Result<bool> {
    let table = "SELECT count(*), count(*) FILTER (WHERE name='purged_at') \
        FROM pragma_table_info('app_session_delete_cleanups')";
    let (columns, purged_at): (i64, i64) =
        db.query_row(table, [], |row| Ok((row.get(0)?, row.get(1)?)))?;
    if columns == 0 {
        return Ok(false);
    }
    // Older databases mark no receipt as purged: every delete receipt is left.
    let unpurged = if purged_at == 0 {
        ""
    } else {
        " AND purged_at IS NULL"
    };
    // A chat created again under the id holds no memory work back.
    let sql = format!(
        "SELECT EXISTS(SELECT 1 FROM app_session_delete_cleanups r WHERE r.kind='delete'{unpurged} \
         AND NOT EXISTS(SELECT 1 FROM chats WHERE chats.id=r.session_id))"
    );
    db.query_row(&sql, [], |row| row.get(0))
}
