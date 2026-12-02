CREATE TABLE canon_space_links_v2 (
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
INSERT INTO canon_space_links_v2(project_id,space_id,account_id,role,state,linked_at)
  SELECT project_id,space_id,account_id,role,state,linked_at FROM canon_space_links;
DROP TABLE canon_space_links;
ALTER TABLE canon_space_links_v2 RENAME TO canon_space_links;
