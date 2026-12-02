DROP TABLE IF EXISTS canon_sync_outbox;
DROP TABLE IF EXISTS canon_sync_entities;
CREATE TABLE IF NOT EXISTS canon_space_links (
  project_id TEXT PRIMARY KEY NOT NULL,
  space_id TEXT UNIQUE CHECK (space_id IS NOT NULL OR state = 'importing'),
  account_id TEXT NOT NULL,
  role TEXT NOT NULL CHECK (role IN ('owner','editor','viewer')),
  state TEXT NOT NULL CHECK (state IN ('importing','linked','detached')),
  import_id TEXT CHECK (state <> 'importing' OR import_id IS NOT NULL),
  client_key TEXT CHECK (state <> 'importing' OR client_key IS NOT NULL),
  space_name TEXT CHECK (state <> 'importing' OR space_name IS NOT NULL),
  done_sent INTEGER NOT NULL DEFAULT 0 CHECK (done_sent IN (0,1) AND (done_sent = 0 OR (state = 'importing' AND space_id IS NOT NULL))),
  linked_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS canon_upload_cancels (
  client_key TEXT PRIMARY KEY NOT NULL, project_id TEXT NOT NULL, account_id TEXT NOT NULL, space_id TEXT,
  space_name TEXT NOT NULL, orphan INTEGER NOT NULL DEFAULT 0 CHECK (orphan IN (0,1)), created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS canon_upload_cancels_project ON canon_upload_cancels(project_id);
CREATE TABLE IF NOT EXISTS canon_retained (
  project_id TEXT NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('epic','plan','tag','session_link','spec_binding','spec_draft')),
  id TEXT NOT NULL,
  row TEXT NOT NULL CHECK (json_valid(row)),
  retained_at INTEGER NOT NULL,
  import_id TEXT,
  PRIMARY KEY (kind, id, retained_at)
);
CREATE INDEX IF NOT EXISTS canon_retained_project ON canon_retained(project_id);
