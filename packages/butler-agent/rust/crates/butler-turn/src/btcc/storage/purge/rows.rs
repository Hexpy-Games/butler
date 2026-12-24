//! The statements that remove one bounded page of rows.
use rusqlite::Connection;

use super::super::{StorageError, StorageResult, migration::table_exists};

/// A table whose rows belong to whatever its key column names.
#[derive(Clone, Copy)]
pub(super) struct Keyed {
    pub table: &'static str,
    pub column: &'static str,
    /// What identifies one row: `rowid`, or the key of a table without one.
    identity: &'static str,
}

const fn keyed(table: &'static str, column: &'static str) -> Keyed {
    Keyed {
        table,
        column,
        identity: "rowid",
    }
}

/// Keyed by turn id; tool calls and Work bindings are removed separately.
pub(super) const TURN_TABLES: &[Keyed] = &[
    keyed("btcc_delivery_outbox", "turn_id"),
    keyed("btcc_canonical_deliveries", "turn_id"),
    keyed("btcc_checkpoints", "turn_id"),
    keyed("btcc_state_claims", "turn_id"),
    keyed("btcc_model_round_acceptances", "turn_id"),
    keyed("btcc_model_route_events", "turn_id"),
    keyed("btcc_context_compactions", "turn_id"),
    keyed("btcc_stop_requests", "turn_id"),
    keyed("btcc_terminal_settlement_wakes", "turn_id"),
    keyed("btcc_wake_authorizations", "source_turn_id"),
    keyed("btcc_wake_request_facts", "turn_id"),
    Keyed {
        table: "agent_acceptance_reclaims",
        column: "turn_id",
        identity: "turn_id",
    },
    keyed("btcc_guided_work_closeout_diagnostics", "turn_id"),
    keyed("btcc_progress_events", "turn_id"),
];

/// Keyed by session id. Work effect blockers, context documents and admission
/// claims need their own conditions.
pub(super) const SESSION_TABLES: &[Keyed] = &[
    keyed("btcc_guided_work_session_heads", "session_id"),
    keyed("btcc_continuation_triggers", "session_id"),
    keyed("btcc_authority_requests", "owner_session_id"),
    keyed("btcc_authority_requests", "source_session_id"),
    keyed("btcc_conversation_permissions", "owner_session_id"),
    keyed("btcc_permission_rules", "owner_session_id"),
    keyed("btcc_subsession_endings", "session_id"),
    keyed("agent_pending_ask_changes", "owner"),
    keyed("agent_task_graph_changes", "session_id"),
];

/// One page of the rows whose key is in the JSON array `?1`.
pub(super) fn delete_by(db: &Connection, rows: Keyed, ids: &str) -> StorageResult<usize> {
    if !table_exists(db, rows.table).map_err(StorageError::sqlite)? {
        return Ok(0);
    }
    let Keyed {
        table,
        column,
        identity,
    } = rows;
    let sql = format!(
        "DELETE FROM {table} WHERE {identity} IN (SELECT {identity} FROM {table} \
         WHERE {column} IN (SELECT value FROM json_each(?1)) LIMIT 256)"
    );
    db.execute(&sql, [ids]).map_err(StorageError::sqlite)
}

/// Purge-session Work that no turn or head of another session uses. A binding
/// kept from an earlier purge has no turn any more and is no use.
macro_rules! unshared_works {
    () => {
        "SELECT w.work_id FROM btcc_guided_works w \
         WHERE w.session_id IN (SELECT value FROM json_each(?1)) \
         AND NOT EXISTS(SELECT 1 FROM btcc_guided_turn_work_bindings b WHERE b.work_id=w.work_id \
           AND b.session_id NOT IN (SELECT value FROM json_each(?1)) \
           AND EXISTS(SELECT 1 FROM btcc_turns t WHERE t.turn_id=b.turn_id)) \
         AND NOT EXISTS(SELECT 1 FROM btcc_guided_work_session_heads h WHERE h.work_id=w.work_id \
           AND h.session_id NOT IN (SELECT value FROM json_each(?1)))"
    };
}
pub(super) const UNSHARED_WORKS: &str = unshared_works!();

/// Purge-session Work that another session uses too.
pub(super) const SHARED_WORKS: &str = concat!(
    "SELECT s.work_id FROM btcc_guided_works s \
     WHERE s.session_id IN (SELECT value FROM json_each(?1)) AND s.work_id NOT IN (",
    unshared_works!(),
    ")"
);

/// No result of Work that stays whole, or of any Work outside the purge, names
/// the call.
const UNNAMED_CALL: &str = concat!(
    "NOT EXISTS(SELECT 1 FROM btcc_guided_work_results r \
     WHERE r.tool_call_id=btcc_guided_tool_calls.call_id AND r.work_id NOT IN (",
    unshared_works!(),
    "))"
);

/// The calls a purge removes: unnamed ones that are not a plan, checkpoint,
/// review or disposition record of Work that stays. `?1` holds the sessions.
pub(super) fn removable_calls(db: &Connection) -> StorageResult<String> {
    let erased = erased_works(db)?;
    let result = "CASE WHEN json_valid(result_json) THEN result_json END";
    Ok(format!(
        "{UNNAMED_CALL} AND NOT (status='completed' AND tool_name IN ({tools}) \
         AND COALESCE(json_extract({result},'$.output.work.work_id'),\
         json_extract({result},'$.work.work_id'),'') IN (SELECT work_id \
         FROM btcc_guided_works WHERE work_id NOT IN ({erased})))",
        tools = butler_canon::work_record_tools!(),
    ))
}

/// One page of the bindings of the turns in `?2` whose Work is erased.
pub(super) fn delete_bindings(
    db: &Connection,
    sessions: &str,
    turns: &str,
) -> StorageResult<usize> {
    let erased = erased_works(db)?;
    db.execute(
        &format!(
            "DELETE FROM btcc_guided_turn_work_bindings WHERE rowid IN (\
             SELECT rowid FROM btcc_guided_turn_work_bindings \
             WHERE turn_id IN (SELECT value FROM json_each(?2)) \
             AND work_id IN ({erased}) LIMIT 256)"
        ),
        [sessions, turns],
    )
    .map_err(StorageError::sqlite)
}

/// Unshared Work whose records all go: not linked by a Canon epic.
pub(super) fn erased_works(db: &Connection) -> StorageResult<String> {
    let canon = table_exists(db, "canon_epic_work_links").map_err(StorageError::sqlite)?;
    let unlinked = if canon {
        " AND NOT EXISTS(SELECT 1 FROM canon_epic_work_links c WHERE c.btcc_work_id=w.work_id)"
    } else {
        ""
    };
    Ok(format!("{UNSHARED_WORKS}{unlinked}"))
}
