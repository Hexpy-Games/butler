//! Task drafts: text a person has started, private to this Butler.
use super::super::AppStorageError;
use rusqlite::Connection;

pub(super) fn create(db: &Connection) -> Result<(), AppStorageError> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS app_canon_drafts(
      id TEXT PRIMARY KEY, project_id TEXT NOT NULL, revision INTEGER NOT NULL, kept INTEGER NOT NULL CHECK(kept IN (0,1)),
      body TEXT NOT NULL, updated_at TEXT NOT NULL);
      CREATE INDEX IF NOT EXISTS app_canon_drafts_project ON app_canon_drafts(project_id,updated_at DESC);")
        .map_err(AppStorageError::sqlite)
}
