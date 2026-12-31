use rusqlite::Connection;

use crate::btcc::StorageCode;
use crate::btcc::storage::common::json;
use crate::btcc::storage::{StorageError, StorageResult};
use crate::btcc::turn::{outside_run, user_requested};

/// Whether every turn this turn's work started from was the user's: a delegated
/// turn answers for the turns that delegated and directed it, a result turn for
/// the one that delegated, and an accepted plan's turn for the one that proposed it.
/// The proposing turn must not have begun outside itself.
pub(super) fn requested_by_user(db: &Connection, turn_id: &str) -> StorageResult<bool> {
    let mut query = db
        .prepare(
            "WITH RECURSIVE up(id) AS (
               SELECT ?1
               UNION
               SELECT r.parent_turn_id FROM up JOIN btcc_turns t ON t.turn_id=up.id
               JOIN btcc_session_relations r ON r.child_session_id=t.session_id
               UNION
               SELECT d.source_parent_turn_id FROM up JOIN btcc_turns t ON t.turn_id=up.id
               JOIN btcc_session_relations r ON r.child_session_id=t.session_id
               JOIN btcc_subsession_directions d ON d.relation_id=r.relation_id
               UNION
               SELECT r.parent_turn_id FROM up JOIN btcc_turns t ON t.turn_id=up.id
               JOIN btcc_session_relations r ON r.relation_id=json_extract(t.context_json,'$.subsessionResult.relation_id')
               UNION
               SELECT json_extract(t.context_json,'$.acceptedProposal.turn_id')
               FROM up JOIN btcc_turns t ON t.turn_id=up.id
               WHERE json_extract(t.context_json,'$.acceptedProposal.turn_id') IS NOT NULL
             )
             SELECT t.context_json,
             NOT EXISTS(SELECT 1 FROM btcc_session_relations r WHERE r.child_session_id=t.session_id)
             AND NOT EXISTS(SELECT 1 FROM btcc_session_relations r
                            WHERE r.relation_id=json_extract(t.context_json,'$.subsessionResult.relation_id'))
             AND json_extract(t.context_json,'$.acceptedProposal.turn_id') IS NULL AS is_root
             FROM up LEFT JOIN btcc_turns t ON t.turn_id=up.id
             WHERE is_root OR up.id IN (
               SELECT json_extract(t.context_json,'$.acceptedProposal.turn_id')
               FROM up JOIN btcc_turns t ON t.turn_id=up.id
             )",
        )
        .map_err(StorageError::sqlite)?;
    let mut rows = query.query([turn_id]).map_err(StorageError::sqlite)?;
    let mut found = false;
    while let Some(row) = rows.next().map_err(StorageError::sqlite)? {
        let context: Option<String> = row.get(0).map_err(StorageError::sqlite)?;
        let Some(context) = context else {
            return Ok(false);
        };
        let is_root: bool = row.get(1).map_err(StorageError::sqlite)?;
        let context = json(&context, StorageCode::InvalidTurnContext)?;
        if is_root {
            if !user_requested(&context) {
                return Ok(false);
            }
            found = true;
        } else if outside_run(&context).is_some() {
            return Ok(false);
        }
    }
    Ok(found)
}
