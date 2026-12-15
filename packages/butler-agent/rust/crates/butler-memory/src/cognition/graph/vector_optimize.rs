//! Revision-aware vector pruning evidence, read from the generation graph.

use std::collections::HashSet;

use rusqlite::{Connection, params_from_iter};
use serde_json::Value;

use super::db_error;
use crate::cognition::CognitionResult;

const ELIGIBLE: &str = "
    WHERE u.receipt_json IS NOT NULL AND (
      u.state='superseded'
      OR c.status='superseded'
      OR (u.state='complete' AND j.revision<>c.current_revision
        AND json_extract(j.semantic_graph_state,'$.state')='complete'
        AND (
          EXISTS (
            SELECT 1 FROM memory_projection_jobs current_job
            WHERE current_job.episode_id=j.episode_id AND current_job.revision=c.current_revision
              AND json_extract(current_job.semantic_graph_state,'$.state')='complete'
              AND CASE u.record_kind
                WHEN 'episode' THEN json_extract(current_job.episode_vectors_state,'$.state')
                WHEN 'node' THEN json_extract(current_job.node_vectors_state,'$.state')
              END='complete'
              AND NOT EXISTS (
                SELECT 1 FROM memory_vector_units current_unit
                WHERE current_unit.job_id=current_job.job_id AND current_unit.record_kind=u.record_kind
                  AND current_unit.state NOT IN ('complete','superseded')
              )
          )
          OR (c.status='forgotten' AND NOT EXISTS (
            SELECT 1 FROM memory_projection_jobs current_job
            WHERE current_job.episode_id=j.episode_id AND current_job.revision=c.current_revision
          ))
        ))
    )";

const LIVE: &str = "
    WHERE c.current_revision=j.revision AND c.status='active'
      AND u.receipt_json IS NOT NULL AND u.state!='superseded'";

fn receipt_query(columns: &str, rule: &str, join: &str) -> String {
    format!(
        "SELECT {columns} FROM memory_projection_jobs j
         {join} memory_chunks c ON c.memory_chunk_id=j.episode_id
         {join} memory_vector_units u ON u.job_id=j.job_id {rule}"
    )
}

fn add_receipt_keys(keys: &mut HashSet<String>, receipt: &str) {
    if let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(receipt)
        && let Some(Value::Array(values)) = fields.get("vector_keys")
    {
        for value in values {
            if let Value::String(key) = value
                && !key.is_empty()
            {
                keys.insert(key.clone());
            }
        }
    }
}

fn sorted_difference(eligible: &HashSet<String>, live: &HashSet<String>) -> Vec<String> {
    let mut keys: Vec<_> = eligible.difference(live).cloned().collect();
    keys.sort();
    keys
}

/// Initial selection and write-gate revalidation use the same SQL contract.
pub(super) fn removable_keys(connection: &Connection) -> CognitionResult<Vec<String>> {
    let read = |rule| -> CognitionResult<HashSet<String>> {
        let sql = receipt_query("u.receipt_json", rule, "JOIN");
        let mut statement = connection.prepare(&sql).map_err(db_error)?;
        let mut rows = statement.query([]).map_err(db_error)?;
        let mut keys = HashSet::new();
        while let Some(row) = rows.next().map_err(db_error)? {
            add_receipt_keys(&mut keys, &row.get::<_, String>(0).map_err(db_error)?);
        }
        Ok(keys)
    };
    Ok(sorted_difference(&read(ELIGIBLE)?, &read(LIVE)?))
}

pub(super) fn removable_keys_for_episodes(
    connection: &Connection,
    episode_ids: &[String],
) -> CognitionResult<Vec<String>> {
    if episode_ids.is_empty() {
        return Ok(Vec::new());
    }
    let values = std::iter::repeat_n("(?)", episode_ids.len())
        .collect::<Vec<_>>()
        .join(",");
    // Start with the episode index. Node vectors can have live receipts in
    // other episodes, which are reachable through their indexed node evidence.
    let eligible = receipt_query(
        "u.receipt_json, u.record_kind, u.owner_id",
        ELIGIBLE,
        "CROSS JOIN",
    );
    let live = receipt_query("u.receipt_json, 1", LIVE, "CROSS JOIN");
    let sql = format!(
        "WITH touched(episode_id) AS (VALUES {values}),
         eligible AS ({eligible} AND j.episode_id IN (SELECT episode_id FROM touched))
         SELECT receipt_json, 0 FROM eligible
         UNION ALL
         {live} AND j.episode_id IN (
             SELECT episode_id FROM touched
             UNION
             SELECT e.episode_id FROM eligible
             CROSS JOIN memory_evidence e ON e.node_id=eligible.owner_id
             WHERE eligible.record_kind='node'
         )"
    );
    let mut statement = connection.prepare(&sql).map_err(db_error)?;
    let mut rows = statement
        .query(params_from_iter(episode_ids))
        .map_err(db_error)?;
    let (mut eligible, mut live) = (HashSet::new(), HashSet::new());
    while let Some(row) = rows.next().map_err(db_error)? {
        let keys = if row.get::<_, bool>(1).map_err(db_error)? {
            &mut live
        } else {
            &mut eligible
        };
        add_receipt_keys(keys, &row.get::<_, String>(0).map_err(db_error)?);
    }
    Ok(sorted_difference(&eligible, &live))
}
