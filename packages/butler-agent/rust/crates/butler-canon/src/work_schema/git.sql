CREATE TABLE IF NOT EXISTS canon_epic_git (
  epic_id TEXT NOT NULL REFERENCES canon_epics(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (kind IN ('branch','commit','pr')),
  repo TEXT NOT NULL DEFAULT '',
  ref TEXT NOT NULL,
  title TEXT,
  linked_tip TEXT,
  tip TEXT,
  worked INTEGER NOT NULL DEFAULT 0 CHECK (worked IN (0,1)),
  pushed_tip TEXT,
  linked_at INTEGER NOT NULL,
  linked_by TEXT NOT NULL CHECK (json_valid(linked_by)),
  PRIMARY KEY (epic_id, kind, repo, ref)
) WITHOUT ROWID;
