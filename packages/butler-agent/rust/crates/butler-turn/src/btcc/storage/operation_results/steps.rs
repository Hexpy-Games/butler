pub(in crate::btcc::storage) use butler_canon::store::outside_turn_sql;
use butler_canon::store::{outside_text_sql, outside_text_test_sql};
use rusqlite::{Connection, OptionalExtension, params};

use super::super::{StorageError, StorageResult};
use super::contracts::*;
use crate::btcc::StorageCode;

pub(in crate::btcc::storage) const OUTCOME: &str = r"CASE
  WHEN c.status IN ('cancelled', 'failed') THEN c.status
  WHEN json_type(c.result_json) = 'object' AND (
    json_type(c.result_json, '$.ok') = 'false'
    OR json_type(c.result_json, '$.timed_out') = 'true'
    OR (
      json_type(c.result_json, '$.exit_code') IN ('integer', 'real')
      AND json_extract(c.result_json, '$.exit_code') != 0
    )
  ) THEN 'failed'
  ELSE c.status
END";

// Use the turns' own session rows; the binding indexes identify Work membership.
/// A turn that did not begin outside does not get the steps of one that did.
pub(in crate::btcc::storage) fn earlier_turns(session: &str) -> String {
    let caller = outside_turn_sql("caller");
    let member = outside_turn_sql("member");
    format!(
        "SELECT earlier.turn_id
FROM btcc_guided_turn_work_bindings current INDEXED BY idx_btcc_guided_turn_current_work
CROSS JOIN btcc_turns caller ON caller.turn_id = current.turn_id
CROSS JOIN btcc_guided_turn_work_bindings earlier INDEXED BY idx_btcc_guided_turn_work_history
  ON earlier.work_id = current.work_id
CROSS JOIN btcc_turns member ON member.turn_id = earlier.turn_id
WHERE current.turn_id = ?1 AND current.is_current = 1
  AND earlier.is_current = 1 AND earlier.turn_id != current.turn_id
  AND caller.session_id = {session} AND member.session_id = caller.session_id
  AND ({caller} OR NOT {member})"
    )
}

/// Whether `viewer` did not begin outside while one of `turns` did.
pub(in crate::btcc::storage) fn withheld(
    db: &Connection,
    viewer: &str,
    turns: &[String],
) -> StorageResult<bool> {
    let viewer_outside = outside_turn_sql("viewer");
    let writer_outside = outside_turn_sql("writer");
    let turns = serde_json::to_string(turns).map_err(|source| {
        StorageError::new(
            StorageCode::DurableWorkSerializationFailed,
            source.to_string(),
        )
        .with_source(source)
    })?;
    db.query_row(
        &format!("SELECT NOT {viewer_outside} AND EXISTS(SELECT 1 FROM btcc_turns writer WHERE writer.turn_id IN (SELECT value FROM json_each(?2)) AND {writer_outside}) FROM btcc_turns viewer WHERE viewer.turn_id=?1"),
        params![viewer, turns],
        |row| row.get(0),
    )
    .map_err(StorageError::sqlite)
}

pub(in crate::btcc::storage) fn text_withheld(
    db: &Connection,
    viewer: &str,
    turns: &[String],
) -> StorageResult<bool> {
    let writer = outside_text_sql("writer");
    let marked = format!(
        "EXISTS(SELECT 1 FROM btcc_turns writer
        WHERE writer.turn_id IN (SELECT value FROM json_each(?2)) AND {writer})"
    );
    let test = outside_text_test_sql(&marked, "viewer");
    let turns = serde_json::to_string(turns).map_err(|source| {
        StorageError::new(
            StorageCode::DurableWorkSerializationFailed,
            source.to_string(),
        )
        .with_source(source)
    })?;
    db.query_row(
        &format!("SELECT {test} FROM btcc_turns viewer WHERE viewer.turn_id=?1"),
        params![viewer, turns],
        |row| row.get(0),
    )
    .map_err(StorageError::sqlite)
}

fn candidates(session: &str) -> String {
    let earlier = earlier_turns(session);
    let caller = outside_turn_sql("caller");
    let member = outside_turn_sql("member");
    format!(
        "WITH earlier_turns AS ({earlier}),
candidate_calls AS MATERIALIZED (
  SELECT rowid FROM btcc_guided_tool_calls INDEXED BY idx_btcc_guided_tool_calls_turn
  WHERE turn_id = ?1
  UNION
  SELECT c.rowid FROM earlier_turns
  CROSS JOIN btcc_guided_tool_calls c INDEXED BY idx_btcc_guided_tool_calls_turn
    ON c.turn_id = earlier_turns.turn_id
  UNION
  SELECT c.rowid FROM btcc_guided_work_results attached
  CROSS JOIN btcc_guided_tool_calls c ON c.call_id = attached.tool_call_id
  CROSS JOIN btcc_turns member ON member.turn_id = c.turn_id
  CROSS JOIN btcc_turns caller ON caller.turn_id = ?1
  WHERE attached.work_id = ?2 AND ({caller} OR NOT {member})
)"
    )
}

/// SQL used by the journal-ordered operation result page.
pub fn operation_result_page_sql() -> String {
    let candidates = candidates("?12");
    format!(
        "{candidates}
SELECT call_id, turn_id, c.rowid, tool_name, {OUTCOME}, started_at,
  substr(arguments_json, 1, 240), result_sha256
FROM candidate_calls
CROSS JOIN btcc_guided_tool_calls c ON c.rowid = candidate_calls.rowid
WHERE candidate_calls.rowid > ?3 AND candidate_calls.rowid <= ?4
  AND result_json IS NOT NULL
  AND tool_name NOT IN ('list_operation_results', 'read_operation_results')
  AND (?5 = '' OR tool_name = ?6)
  AND (?7 = '' OR {OUTCOME} = ?8)
  AND (?9 = '' OR instr(lower(arguments_json), lower(?10)) > 0)
ORDER BY candidate_calls.rowid
LIMIT ?11"
    )
}

/// SQL used to compute the operation result paging boundary.
pub fn operation_result_through_sql() -> String {
    let candidates = candidates("?3");
    format!(
        "{candidates} SELECT COALESCE((SELECT rowid FROM candidate_calls ORDER BY rowid DESC LIMIT 1), 0)"
    )
}

pub(super) fn discover_work(
    db: &Connection,
    input: &OperationResultDiscoveryInput,
) -> StorageResult<OperationResultDiscovery> {
    let work = input.work_id.as_deref().unwrap_or("");
    let through = input.through.map(Ok).unwrap_or_else(|| {
        db.query_row(
            &operation_result_through_sql(),
            params![input.turn_id, work, input.session_id],
            |row| row.get::<_, f64>(0),
        )
        .map_err(StorageError::sqlite)
    })?;
    let tool = input.tool_name.as_deref().unwrap_or("");
    let status = input.status.as_deref().unwrap_or("");
    let mut statement = db
        .prepare(&operation_result_page_sql())
        .map_err(StorageError::sqlite)?;
    let mut entries = statement
        .query_map(
            params![
                input.turn_id,
                work,
                input.cursor,
                through,
                tool,
                tool,
                status,
                status,
                input.query,
                input.query,
                input.limit + 1.0,
                input.session_id
            ],
            |row| {
                Ok(OperationResultDiscoveryEntry {
                    call_id: row.get(0)?,
                    origin_turn_id: row.get(1)?,
                    ordinal: row.get(2)?,
                    tool_name: row.get(3)?,
                    status: row.get(4)?,
                    started_at: row.get(5)?,
                    request_preview: row.get(6)?,
                    result_sha256: row.get::<_, Option<String>>(7)?.unwrap_or_default(),
                })
            },
        )
        .map_err(StorageError::sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(StorageError::sqlite)?;
    let limit = butler_core::json::saturating_usize(input.limit.max(0.0));
    let has_more = entries.len() > limit;
    entries.truncate(limit);
    let next_cursor = has_more
        .then(|| entries.last().map(|entry| entry.ordinal))
        .flatten();
    let writers = entries
        .iter()
        .map(|entry| entry.origin_turn_id.clone())
        .collect::<Vec<_>>();
    let outside_field = text_withheld(db, &input.turn_id, &writers)?.then_some("read_outside");
    Ok(OperationResultDiscovery {
        outside_field,
        entries,
        through,
        next_cursor,
    })
}

pub(super) fn direct_turn(db: &Connection, input: &ExactResultRangeInput) -> StorageResult<String> {
    let earlier = earlier_turns("?3");
    let sql = format!(
        "SELECT c.turn_id FROM btcc_guided_tool_calls c
        WHERE c.call_id = ?2 AND (c.turn_id = ?1 OR c.turn_id IN ({earlier}))"
    );
    db.query_row(
        &sql,
        params![input.turn_id, input.result_ref, input.session_id],
        |row| row.get(0),
    )
    .optional()
    .map_err(StorageError::sqlite)?
    .ok_or_else(|| error(StorageCode::OperationResultMissingOrScopeMismatch))
}

pub(super) fn reject_attachment(db: &Connection, call_id: &str) -> StorageResult<()> {
    let attached: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM btcc_guided_work_results WHERE tool_call_id = ?1)",
            [call_id],
            |row| row.get(0),
        )
        .map_err(StorageError::sqlite)?;
    if attached {
        return Err(error(StorageCode::OperationResultMissingOrScopeMismatch));
    }
    Ok(())
}
