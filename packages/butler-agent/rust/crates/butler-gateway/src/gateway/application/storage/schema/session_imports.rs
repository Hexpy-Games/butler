use rusqlite::Connection;

use super::AppStorageError;

pub(super) fn create(db: &mut Connection) -> Result<(), AppStorageError> {
    let tx = db.transaction().map_err(AppStorageError::sqlite)?;
    tx.execute_batch(SCHEMA).map_err(AppStorageError::sqlite)?;
    tx.commit().map_err(AppStorageError::sqlite)
}

const SCHEMA: &str = r"
CREATE TABLE IF NOT EXISTS app_agent_session_imports (
 chat_id TEXT PRIMARY KEY REFERENCES chats(id) ON DELETE CASCADE,
 run_id TEXT NOT NULL, agent TEXT NOT NULL, source_session_id TEXT NOT NULL,
 state TEXT NOT NULL CHECK(state IN ('pending','ready')),
 summary TEXT, turns INTEGER NOT NULL DEFAULT 0, through_rowid INTEGER NOT NULL DEFAULT 0,
 imported_at TEXT NOT NULL, UNIQUE(agent, source_session_id)
);
CREATE INDEX IF NOT EXISTS app_agent_session_imports_run_idx
 ON app_agent_session_imports(agent,run_id,state);
CREATE TABLE IF NOT EXISTS app_agent_import_runs (
 agent TEXT PRIMARY KEY, run_id TEXT NOT NULL, started_at TEXT NOT NULL,
 result_json TEXT, finished_at TEXT
);
DROP VIEW IF EXISTS app_pending_chats;
CREATE VIEW app_pending_chats AS
 SELECT target_session_id AS chat_id FROM app_session_branches WHERE state='prepared'
 UNION ALL SELECT chat_id FROM app_agent_session_imports WHERE state='pending';

CREATE TRIGGER IF NOT EXISTS session_import_queue_guard BEFORE INSERT ON session_queued_messages
 WHEN EXISTS(SELECT 1 FROM app_agent_session_imports WHERE chat_id=NEW.chat_id AND state='pending')
 BEGIN SELECT RAISE(ABORT,'session_import_pending'); END;
CREATE TRIGGER IF NOT EXISTS session_import_turn_guard BEFORE INSERT ON turns
 WHEN EXISTS(SELECT 1 FROM app_agent_session_imports WHERE chat_id=NEW.chat_id AND state='pending')
 BEGIN SELECT RAISE(ABORT,'session_import_pending'); END;
CREATE TRIGGER IF NOT EXISTS session_import_automation_guard BEFORE INSERT ON app_automations
 WHEN EXISTS(SELECT 1 FROM app_agent_session_imports WHERE chat_id=NEW.target_session_id AND state='pending')
 BEGIN SELECT RAISE(ABORT,'session_import_pending'); END;
CREATE TRIGGER IF NOT EXISTS session_import_relocation_guard BEFORE INSERT ON app_session_relocations
 WHEN EXISTS(SELECT 1 FROM app_agent_session_imports WHERE chat_id=NEW.session_id AND state='pending')
 BEGIN SELECT RAISE(ABORT,'session_import_pending'); END;
";
