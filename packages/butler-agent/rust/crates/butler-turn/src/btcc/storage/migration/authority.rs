use rusqlite::Connection;

use super::{column_exists, ensure_column, table_definition};
use crate::btcc::storage::schema::authority::AUTHORITY_SCHEMA;

pub(super) fn migrate(db: &Connection) -> rusqlite::Result<()> {
    let Some(definition) = table_definition(db, "btcc_authority_requests")? else {
        return Ok(());
    };
    permission_columns(db)?;
    if !requires_rewrite(db, &definition)? {
        return Ok(());
    }

    let table = "btcc_authority_requests_af02d_legacy";
    db.execute_batch(&format!(
        "DROP TRIGGER IF EXISTS pending_ask_suspended; \
         ALTER TABLE btcc_authority_requests RENAME TO {table}; \
         DROP INDEX IF EXISTS idx_btcc_authority_requests_owner_pending; \
         DROP INDEX IF EXISTS idx_btcc_authority_requests_slot_action; \
         DROP INDEX IF EXISTS idx_btcc_questions_owner_turn; \
         DROP INDEX IF EXISTS idx_btcc_authority_typed; \
         DROP INDEX IF EXISTS idx_btcc_questions_deferred; \
         DROP INDEX IF EXISTS idx_btcc_permission_sources;"
    ))?;
    db.execute_batch(AUTHORITY_SCHEMA)?;

    let private_alternative = source(db, table, "private_alternative_input", "NULL")?;
    let close_reason = source(db, table, "close_reason", "NULL")?;
    let close_scope = source(db, table, "close_scope", "NULL")?;
    let closed_at = source(db, table, "closed_at", "NULL")?;
    let source_call_id = source(db, table, "source_call_id", "NULL")?;
    let allow_scope = source(db, table, "allow_scope", "'once'")?;
    db.execute_batch(&format!(
        "INSERT INTO btcc_authority_requests (request_id, request_ref, identity_sha256, \
         owner_session_id, source_session_id, source_turn_id, source_work_id, workspace_path, \
         plan_revision_id, action_key, authority_generation, capability, normalized_target, \
         normalized_input_json, model_ref, reasoning_effort, category, reason, executable, \
         command_count, decision, schedule_client_message_id, schedule_input_text, \
         private_alternative_input, outcome, outcome_receipt_json, close_reason, close_scope, \
         closed_at, created_at, updated_at, source_call_id, allow_scope, reusable, execution_access_mode, \
         composer_access_mode, composer_root_turn_id, composer_revision, folder_offer_json, turn_grant_key) \
         SELECT request_id, request_ref, identity_sha256, owner_session_id, source_session_id, \
         source_turn_id, source_work_id, workspace_path, plan_revision_id, action_key, \
         authority_generation, capability, normalized_target, normalized_input_json, model_ref, \
         reasoning_effort, category, reason, executable, command_count, decision, \
         schedule_client_message_id, schedule_input_text, {private_alternative}, outcome, \
         outcome_receipt_json, {close_reason}, {close_scope}, {closed_at}, created_at, updated_at, \
         {source_call_id}, {allow_scope}, reusable, execution_access_mode, \
         composer_access_mode, composer_root_turn_id, composer_revision, folder_offer_json, turn_grant_key FROM {table} ORDER BY rowid; DROP TABLE {table};"
    ))
}

pub(super) fn permission_rule_kinds(db: &Connection) -> rusqlite::Result<()> {
    let Some(definition) = table_definition(db, "btcc_permission_rules")? else {
        return Ok(());
    };
    if [
        "'read_folder'",
        "'write_folder'",
        "'command_folder'",
        "'read_folder_ask'",
        "'write_folder_ask'",
        "'command_folder_ask'",
    ]
    .iter()
    .all(|kind| definition.contains(kind))
    {
        return Ok(());
    }
    db.execute_batch(
        "ALTER TABLE btcc_permission_rules RENAME TO btcc_permission_rules_legacy;
         DROP INDEX IF EXISTS idx_btcc_permission_rules_active;
         DROP INDEX IF EXISTS idx_btcc_permission_rules_owner;",
    )?;
    db.execute_batch(AUTHORITY_SCHEMA)?;
    db.execute_batch(
        "INSERT INTO btcc_permission_rules
         (rule_id,effect,kind,pattern,owner_session_id,created_at,revoked_at)
         SELECT rule_id,effect,kind,pattern,owner_session_id,created_at,revoked_at
         FROM btcc_permission_rules_legacy;
         DROP TABLE btcc_permission_rules_legacy;",
    )
}

fn permission_columns(db: &Connection) -> rusqlite::Result<()> {
    for (name, declaration) in [
        ("reusable", "INTEGER NOT NULL DEFAULT 1"),
        ("execution_access_mode", "TEXT"),
        ("composer_access_mode", "TEXT"),
        ("composer_root_turn_id", "TEXT"),
        ("composer_revision", "INTEGER"),
        ("folder_offer_json", "TEXT"),
        ("turn_grant_key", "TEXT"),
    ] {
        ensure_column(db, "btcc_authority_requests", name, declaration)?;
    }
    Ok(())
}

fn requires_rewrite(db: &Connection, definition: &str) -> rusqlite::Result<bool> {
    Ok(
        (definition.contains("decision") && !definition.contains("'modified'"))
            || (definition.contains("outcome") && !definition.contains("'uncertain'"))
            || column_exists(db, "btcc_authority_requests", "schedule_state")?
            || column_exists(db, "btcc_authority_requests", "schedule_turn_id")?
            || !column_exists(db, "btcc_authority_requests", "close_reason")?
            || !column_exists(db, "btcc_authority_requests", "close_scope")?
            || !column_exists(db, "btcc_authority_requests", "closed_at")?
            || !definition.contains("'reviewed_effect'")
            || !definition.contains("'session_cancelled'")
            || !definition.contains("'work_abandoned'")
            || !definition.contains("'site'"),
    )
}

fn source(
    db: &Connection,
    table: &str,
    column: &'static str,
    fallback: &'static str,
) -> rusqlite::Result<&'static str> {
    Ok(if column_exists(db, table, column)? {
        column
    } else {
        fallback
    })
}

/// Additive read indexes: permission identity, storage rows and enforcement stay intact.
pub(super) fn permission_indexes(db: &Connection) -> rusqlite::Result<()> {
    let covers_scope: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_index_info('idx_btcc_permissions_active') WHERE name='scope_key')",
        [], |row| row.get(0),
    )?;
    if !covers_scope {
        db.execute_batch("DROP INDEX IF EXISTS idx_btcc_permissions_active")?;
    }
    db.execute_batch(
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_btcc_authority_composer_revision
         ON btcc_authority_requests(composer_root_turn_id,composer_revision DESC)
         WHERE composer_root_turn_id IS NOT NULL;
         CREATE INDEX IF NOT EXISTS idx_btcc_permission_sources
         ON btcc_authority_requests(owner_session_id,created_at,workspace_path,capability,
         normalized_target,normalized_input_json,decision,allow_scope)
         WHERE decision='allowed' AND allow_scope='conversation';
         CREATE INDEX IF NOT EXISTS idx_btcc_permissions_active
         ON btcc_conversation_permissions(created_at DESC,grant_ref,owner_session_id,workspace_path,revoked_at,scope_key)
         WHERE revoked_at IS NULL;",
    )
}

/// The preview tools are gone: revoke the conversation grants their requests
/// created, then drop the requests.
pub(super) fn drop_preview_requests(db: &Connection) -> rusqlite::Result<()> {
    const PREVIEW: [&str; 2] = ["preview_start", "preview_stop"];
    let found: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM btcc_authority_requests \
         WHERE capability IN ('preview_start','preview_stop'))",
        [],
        |row| row.get(0),
    )?;
    if !found {
        return Ok(());
    }
    let grants = crate::btcc::authority::grants_of_capabilities(db, &PREVIEW)
        .map_err(|error| rusqlite::Error::UserFunctionError(Box::new(error)))?;
    for grant in grants {
        db.execute(
            "UPDATE btcc_conversation_permissions \
             SET revoked_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') \
             WHERE grant_ref=?1 AND revoked_at IS NULL",
            [grant],
        )?;
    }
    db.execute(
        "DELETE FROM btcc_authority_requests WHERE capability IN ('preview_start','preview_stop')",
        [],
    )?;
    Ok(())
}
