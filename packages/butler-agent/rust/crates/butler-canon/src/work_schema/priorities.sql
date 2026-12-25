CREATE TABLE IF NOT EXISTS canon_priorities (
  project_id TEXT PRIMARY KEY NOT NULL,
  levels TEXT NOT NULL CHECK (json_valid(levels)),
  revision INTEGER NOT NULL CHECK (revision > 0),
  updated_at INTEGER NOT NULL,
  updated_by TEXT NOT NULL CHECK (json_valid(updated_by))
);
