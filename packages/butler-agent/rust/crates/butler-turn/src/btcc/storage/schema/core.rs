// Source-compatible SQLite schema; additive `IF NOT EXISTS` statements preserve deployed data.
pub(in crate::btcc::storage) const CORE_SCHEMA: &str = r"
CREATE TABLE IF NOT EXISTS btcc_messages (
  message_id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  turn_id TEXT NOT NULL,
  role TEXT NOT NULL,
  content TEXT NOT NULL,
  idempotency_key TEXT NOT NULL UNIQUE,
  created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS btcc_inbound_inbox (
  inbox_id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  trigger_key TEXT NOT NULL,
  turn_id TEXT NOT NULL,
  admission_input_hash TEXT NOT NULL,
  command_json TEXT NOT NULL,
  status TEXT NOT NULL,
  UNIQUE(session_id, trigger_key)
);

CREATE TABLE IF NOT EXISTS btcc_continuation_triggers (
  trigger_id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  turn_id TEXT NOT NULL,
  source_turn_id TEXT NOT NULL,
  authorization_ref TEXT NOT NULL,
  content TEXT NOT NULL,
  idempotency_key TEXT NOT NULL UNIQUE,
  created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS btcc_wake_authorizations (
  source_turn_id TEXT NOT NULL,
  authorization_ref TEXT NOT NULL,
  result_scope_ref TEXT NOT NULL DEFAULT '',
  created_at TEXT NOT NULL,
  PRIMARY KEY (source_turn_id, authorization_ref, result_scope_ref)
);

CREATE TABLE IF NOT EXISTS btcc_wake_request_facts (
  turn_id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  trigger_key TEXT NOT NULL,
  trigger_id TEXT NOT NULL UNIQUE,
  source_turn_id TEXT NOT NULL,
  authorization_ref TEXT NOT NULL,
  result_scope_ref TEXT NOT NULL DEFAULT '',
  content TEXT NOT NULL,
  created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_btcc_wake_request_facts_source
ON btcc_wake_request_facts(source_turn_id, authorization_ref, result_scope_ref);

CREATE TABLE IF NOT EXISTS btcc_progress_events (
  event_id TEXT PRIMARY KEY,
  action_id TEXT NOT NULL UNIQUE,
  session_id TEXT NOT NULL,
  turn_id TEXT NOT NULL,
  session_sequence INTEGER NOT NULL,
  turn_sequence INTEGER NOT NULL,
  event_fingerprint TEXT NOT NULL,
  event_json TEXT NOT NULL,
  destination_json TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('pending', 'published')),
  created_at TEXT NOT NULL,
  UNIQUE(turn_id, event_fingerprint)
);

CREATE INDEX IF NOT EXISTS idx_btcc_progress_events_pending_page
ON btcc_progress_events(session_sequence, event_id)
WHERE status = 'pending';

CREATE INDEX IF NOT EXISTS idx_btcc_progress_events_pending_session_page
ON btcc_progress_events(session_id, session_sequence, event_id)
WHERE status='pending';

CREATE INDEX IF NOT EXISTS idx_btcc_progress_events_turn
ON btcc_progress_events(turn_id, turn_sequence);

CREATE INDEX IF NOT EXISTS idx_btcc_progress_events_session
ON btcc_progress_events(session_id, session_sequence);

CREATE TABLE IF NOT EXISTS btcc_admission_claims (
  claim_id TEXT PRIMARY KEY,
  inbox_id TEXT NOT NULL UNIQUE,
  owner_id TEXT NOT NULL,
  owner_generation INTEGER NOT NULL,
  lease_generation INTEGER NOT NULL,
  status TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS btcc_runtime_owners (
  owner_id TEXT PRIMARY KEY,
  host_id TEXT NOT NULL,
  process_id INTEGER NOT NULL,
  process_started_at_ms INTEGER NOT NULL,
  owner_generation INTEGER NOT NULL,
  status TEXT NOT NULL,
  registered_at TEXT NOT NULL,
  closed_at TEXT
);

CREATE TABLE IF NOT EXISTS btcc_records (
  record_id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  sha256 TEXT NOT NULL,
  content_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS btcc_turns (
  turn_id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  inbox_id TEXT NOT NULL UNIQUE,
  trigger_key TEXT NOT NULL,
  original_message_id TEXT NOT NULL,
  original_message TEXT NOT NULL,
  admission_snapshot_ref TEXT NOT NULL,
  model_selection_json TEXT NOT NULL,
  route_state_json TEXT,
  continuation_budget_json TEXT,
  context_json TEXT NOT NULL,
  progress_destination_json TEXT,
  semantic_state TEXT NOT NULL CHECK (
    semantic_state IN ('admitted', 'delivery_committed', 'delivered', 'cancelled')
  ),
  authority_continuation_json TEXT,
  suspension_reason TEXT CHECK (
    suspension_reason IS NULL OR
    suspension_reason IN ('authority_pending', 'waiting_for_worker')
  ),
  active_checkpoint_id TEXT,
  route TEXT CHECK (route IS NULL OR route IN ('direct', 'assisted', 'managed')),
  final_payload_json TEXT,
  delivery_outbox_id TEXT,
  canonical_assistant_message_id TEXT,
  revision INTEGER NOT NULL,
  execution_fence INTEGER NOT NULL,
  final_disposition TEXT CHECK (
    final_disposition IS NULL OR final_disposition IN ('completed', 'cancelled')
  )
);

CREATE INDEX IF NOT EXISTS idx_btcc_turns_session ON btcc_turns(session_id);

CREATE TABLE IF NOT EXISTS btcc_model_route_events (
  event_id TEXT PRIMARY KEY,
  turn_id TEXT NOT NULL,
  route_digest TEXT NOT NULL,
  event_type TEXT NOT NULL,
  round_id TEXT NOT NULL,
  candidate_index INTEGER NOT NULL,
  transport_attempt INTEGER,
  model_ref TEXT NOT NULL,
  error_code TEXT,
  failure_disposition TEXT CHECK (
    failure_disposition IS NULL OR failure_disposition IN ('retry', 'advance', 'surface')
  ),
  created_at TEXT NOT NULL,
  UNIQUE(turn_id, event_type, round_id, candidate_index, transport_attempt, model_ref)
);

CREATE TABLE IF NOT EXISTS btcc_model_round_acceptances (
  acceptance_id TEXT PRIMARY KEY,
  turn_id TEXT NOT NULL,
  round_id TEXT NOT NULL,
  route_digest TEXT NOT NULL,
  candidate_index INTEGER NOT NULL,
  checkpoint_id TEXT NOT NULL,
  checkpoint_revision INTEGER NOT NULL,
  model_ref TEXT NOT NULL,
  transport_attempt INTEGER NOT NULL,
  normalized_response_json TEXT NOT NULL,
  provider_identity_json TEXT,
  created_at TEXT NOT NULL,
  payload_state INTEGER NOT NULL DEFAULT 0,
  continuation_delta_json TEXT,
  UNIQUE(turn_id, round_id, route_digest, candidate_index, model_ref)
);


CREATE TABLE IF NOT EXISTS btcc_terminal_settlement_wakes (
  turn_id TEXT PRIMARY KEY,
  semantic_state TEXT NOT NULL,
  settled_at TEXT NOT NULL
);

CREATE TRIGGER IF NOT EXISTS btcc_terminal_settlement_wake_on_insert
AFTER INSERT ON btcc_turns
WHEN NEW.semantic_state IN ('delivered', 'cancelled')
BEGIN
  INSERT OR IGNORE INTO btcc_terminal_settlement_wakes (
    turn_id, semantic_state, settled_at
  ) VALUES (NEW.turn_id, NEW.semantic_state, datetime('now'));
END;

CREATE TRIGGER IF NOT EXISTS btcc_terminal_settlement_wake_on_update
AFTER UPDATE OF semantic_state ON btcc_turns
WHEN NEW.semantic_state IN ('delivered', 'cancelled')
  AND OLD.semantic_state NOT IN ('delivered', 'cancelled')
BEGIN
  INSERT OR IGNORE INTO btcc_terminal_settlement_wakes (
    turn_id, semantic_state, settled_at
  ) VALUES (NEW.turn_id, NEW.semantic_state, datetime('now'));
END;


CREATE TABLE IF NOT EXISTS btcc_checkpoints (
  checkpoint_id TEXT PRIMARY KEY,
  turn_id TEXT NOT NULL,
  turn_revision INTEGER NOT NULL,
  semantic_state TEXT NOT NULL,
  kind TEXT NOT NULL CHECK (kind = 'runtime'),
  checkpoint_revision INTEGER NOT NULL,
  active_claim_id TEXT,
  is_active INTEGER NOT NULL CHECK (is_active IN (0, 1)),
  UNIQUE(turn_id, turn_revision, semantic_state)
);

CREATE TABLE IF NOT EXISTS btcc_state_claims (
  claim_id TEXT PRIMARY KEY,
  turn_id TEXT NOT NULL,
  turn_revision INTEGER NOT NULL,
  semantic_state TEXT NOT NULL,
  checkpoint_id TEXT NOT NULL,
  checkpoint_revision INTEGER NOT NULL,
  execution_fence INTEGER NOT NULL,
  owner_id TEXT NOT NULL,
  owner_generation INTEGER NOT NULL,
  lease_generation INTEGER NOT NULL,
  status TEXT NOT NULL,
  UNIQUE(turn_id, turn_revision, semantic_state)
);

CREATE TABLE IF NOT EXISTS btcc_stop_requests (
  stop_request_id TEXT PRIMARY KEY,
  turn_id TEXT NOT NULL UNIQUE,
  status TEXT NOT NULL,
  observed_turn_revision INTEGER NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS btcc_delivery_outbox (
  outbox_id TEXT PRIMARY KEY,
  turn_id TEXT NOT NULL UNIQUE,
  committed_turn_revision INTEGER NOT NULL,
  payload_id TEXT NOT NULL,
  payload_sha256 TEXT NOT NULL,
  expected_message_id TEXT NOT NULL UNIQUE,
  content TEXT NOT NULL,
  status TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS btcc_guided_tool_calls (
  call_id TEXT PRIMARY KEY,
  turn_id TEXT NOT NULL,
  tool_name TEXT NOT NULL,
  raw_arguments TEXT NOT NULL,
  arguments_json TEXT NOT NULL,
  turn_sequence INTEGER,
  status TEXT NOT NULL,
  result_json TEXT,
  result_sha256 TEXT,
  changed_files_json TEXT,
  read_source TEXT,
  read_source_session TEXT,
  external_content INTEGER,
  error_code TEXT,
  delivery_state TEXT CHECK (
    delivery_state IS NULL OR delivery_state IN (
      'pending_delivery', 'in_flight', 'acknowledged', 'reference_only'
    )
  ),
  delivery_round_id TEXT,
  delivery_response_sha256 TEXT,
  started_at TEXT NOT NULL,
  finished_at TEXT,
  UNIQUE(turn_id, call_id),
  CHECK (
    (delivery_state IS NULL AND delivery_round_id IS NULL AND delivery_response_sha256 IS NULL) OR
    (delivery_state = 'pending_delivery' AND delivery_round_id IS NULL AND delivery_response_sha256 IS NULL) OR
    (delivery_state = 'in_flight' AND delivery_round_id IS NOT NULL AND delivery_response_sha256 IS NULL) OR
    (delivery_state IN ('acknowledged', 'reference_only') AND delivery_round_id IS NOT NULL AND delivery_response_sha256 IS NOT NULL)
  )
);

CREATE INDEX IF NOT EXISTS idx_btcc_guided_tool_calls_turn
ON btcc_guided_tool_calls(turn_id, started_at);







CREATE TABLE IF NOT EXISTS btcc_canonical_deliveries (
  turn_id TEXT PRIMARY KEY,
  outbox_id TEXT NOT NULL UNIQUE,
  assistant_message_id TEXT NOT NULL UNIQUE,
  inserted_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS btcc_context_compactions (
  turn_id TEXT NOT NULL,
  source_digest TEXT NOT NULL,
  covered_units INTEGER NOT NULL,
  summary TEXT NOT NULL,
  PRIMARY KEY (turn_id, source_digest)
);

CREATE TABLE IF NOT EXISTS btcc_context_documents (
  context_ref TEXT PRIMARY KEY,
  content_sha256 TEXT NOT NULL,
  scope_kind TEXT NOT NULL,
  scope_id TEXT NOT NULL,
  projection_class TEXT NOT NULL,
  source_id TEXT NOT NULL,
  source_revision TEXT NOT NULL,
  content TEXT NOT NULL,
  created_at TEXT NOT NULL,
  UNIQUE(scope_kind, scope_id, projection_class, source_id, source_revision)
);
";
