// Source-compatible SQLite schema; additive `IF NOT EXISTS` statements preserve deployed data.
pub(in crate::btcc::storage) const AUTHORITY_SCHEMA: &str = r"
CREATE TABLE IF NOT EXISTS btcc_authority_requests (
  request_id TEXT PRIMARY KEY,
  reusable INTEGER NOT NULL DEFAULT 1,
  execution_access_mode TEXT,
  composer_access_mode TEXT,
  composer_root_turn_id TEXT,
  composer_revision INTEGER,
  folder_offer_json TEXT,
  turn_grant_key TEXT,
  request_ref TEXT NOT NULL UNIQUE,
  identity_sha256 TEXT NOT NULL UNIQUE,
  owner_session_id TEXT NOT NULL,
  source_session_id TEXT NOT NULL,
  source_turn_id TEXT NOT NULL,
  source_call_id TEXT,
  source_work_id TEXT NOT NULL,
  workspace_path TEXT NOT NULL,
  plan_revision_id TEXT NOT NULL,
  action_key TEXT NOT NULL,
  authority_generation INTEGER NOT NULL,
  capability TEXT NOT NULL,
  normalized_target TEXT NOT NULL,
  normalized_input_json TEXT NOT NULL,
  model_ref TEXT NOT NULL,
  reasoning_effort TEXT NOT NULL,
  category TEXT NOT NULL CHECK (category IN ('command', 'reviewed_effect')),
  reason TEXT NOT NULL,
  executable TEXT NOT NULL,
  command_count INTEGER NOT NULL CHECK (command_count >= 1),
  decision TEXT NOT NULL CHECK (decision IN ('pending', 'allowed', 'denied', 'modified')),
  allow_scope TEXT NOT NULL DEFAULT 'once' CHECK (allow_scope IN ('once', 'conversation', 'site')),
  schedule_client_message_id TEXT NOT NULL UNIQUE,
  schedule_input_text TEXT NOT NULL,
  private_alternative_input TEXT,
  outcome TEXT NOT NULL CHECK (outcome IN ('pending', 'applied', 'failed', 'uncertain')),
  outcome_receipt_json TEXT,
  close_reason TEXT CHECK (
    close_reason IS NULL OR
    close_reason IN (
      'session_archived', 'session_permanently_deleted', 'session_cancelled',
      'work_abandoned'
    )
  ),
  close_scope TEXT CHECK (
    close_scope IS NULL OR close_scope IN ('self_session', 'work')
  ),
  closed_at TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  CHECK (
    (close_reason IS NULL AND close_scope IS NULL AND closed_at IS NULL) OR
    (
      close_reason IS NOT NULL AND close_scope IS NOT NULL AND closed_at IS NOT NULL
      AND decision = 'pending' AND outcome = 'pending'
    )
  )
);

CREATE INDEX IF NOT EXISTS idx_btcc_authority_requests_owner_pending
ON btcc_authority_requests(owner_session_id, decision, created_at);

CREATE INDEX IF NOT EXISTS idx_btcc_questions_owner_turn
ON btcc_authority_requests(owner_session_id, capability, source_turn_id);

CREATE INDEX IF NOT EXISTS idx_btcc_authority_typed
ON btcc_authority_requests(source_turn_id) WHERE private_alternative_input IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_btcc_questions_deferred
ON btcc_authority_requests(owner_session_id, created_at)
WHERE capability='ask_user' AND decision='modified' AND close_reason IS NULL
AND outcome_receipt_json IS NULL
AND json_extract(CASE WHEN capability='ask_user' THEN private_alternative_input END,'$.status')='deferred';

CREATE UNIQUE INDEX IF NOT EXISTS idx_btcc_authority_requests_slot_action
ON btcc_authority_requests(source_work_id, plan_revision_id, action_key, capability, authority_generation);

CREATE TABLE IF NOT EXISTS btcc_conversation_permissions (
  grant_ref TEXT PRIMARY KEY, owner_session_id TEXT NOT NULL, workspace_path TEXT NOT NULL,
  scope_key TEXT NOT NULL, title TEXT NOT NULL, description TEXT NOT NULL,
  created_at TEXT NOT NULL, revoked_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_btcc_conversation_permissions_owner
ON btcc_conversation_permissions(owner_session_id, revoked_at);

CREATE TABLE IF NOT EXISTS btcc_permission_rules (
  rule_id TEXT PRIMARY KEY,
  effect TEXT NOT NULL CHECK (effect IN ('allow','deny','ask')),
  kind TEXT NOT NULL CHECK (kind IN ('command_prefix','folder','read_folder','write_folder','command_folder','read_folder_ask','write_folder_ask','command_folder_ask')),
  pattern TEXT NOT NULL,
  owner_session_id TEXT,
  created_at TEXT NOT NULL, revoked_at TEXT,
  CHECK (kind = 'command_prefix' OR effect IN ('allow','ask')),
  CHECK ((effect = 'ask') = (kind IN ('read_folder_ask','write_folder_ask','command_folder_ask'))),
  CHECK (effect <> 'ask' OR owner_session_id IS NULL),
  CHECK (kind <> 'folder' OR owner_session_id IS NULL)
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_btcc_permission_rules_active
ON btcc_permission_rules(effect, kind, pattern, IFNULL(owner_session_id,'')) WHERE revoked_at IS NULL;
CREATE INDEX IF NOT EXISTS idx_btcc_permission_rules_owner
ON btcc_permission_rules(owner_session_id, revoked_at);
";
