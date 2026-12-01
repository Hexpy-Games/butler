DROP TABLE IF EXISTS canon_sync_outbox;
DROP TABLE IF EXISTS canon_sync_entities;
CREATE TABLE IF NOT EXISTS canon_space_links (
  project_id TEXT PRIMARY KEY NOT NULL,
  space_id TEXT NOT NULL UNIQUE,
  account_id TEXT NOT NULL,
  role TEXT NOT NULL CHECK (role IN ('owner','editor','viewer')),
  state TEXT NOT NULL CHECK (state IN ('linked','detached')),
  linked_at INTEGER NOT NULL
);
