//! Read models preserve source order and historical defaults.

mod context;
mod plan_steps;
pub(super) use plan_steps::read as plan_steps;
mod view;

use butler_canon::store::opened_below_sql;
use rusqlite::Connection;

use crate::btcc::work::{WorkContext, WorkTurnScope, WorkView};

use super::super::operation_results::steps;
use super::{StorageError, StorageResult, common};
use crate::btcc::StorageCode;

pub(in crate::btcc::storage) fn view(db: &Connection, work_id: &str) -> StorageResult<WorkView> {
    let row = common::work(db, work_id)?.ok_or_else(|| {
        common::error(
            StorageCode::DurableWorkRecordMissing,
            format!("Durable Work record is missing: {work_id}"),
        )
    })?;
    view::hydrate(db, &row)
}

pub(super) fn bound_view(db: &Connection, turn_id: &str) -> StorageResult<Option<WorkView>> {
    common::bound(db, turn_id)?
        .map(|row| view::hydrate(db, &row))
        .transpose()
}

pub(super) fn load_context(
    db: &Connection,
    scope: &WorkTurnScope,
) -> StorageResult<Option<WorkContext>> {
    common::turn(db, scope)?;
    let work = match common::bound(db, &scope.turn_id)? {
        Some(bound) if common::matches_scope(&bound, scope) => Some(bound),
        Some(_) => None,
        None => common::head(db, &scope.session_id)?
            .filter(|row| common::matches_scope(row, scope) && row.is_open()),
    };
    work.map(|row| context::hydrate(db, &row)).transpose()
}

/// Whether `viewer` did not begin outside while a turn that worked on this Work did.
/// A later record can carry earlier text over, so every bound turn counts.
pub(super) fn withheld(db: &Connection, viewer: &str, work: &WorkView) -> StorageResult<bool> {
    let mut turns = work.writers();
    let mut statement = db
        .prepare(
            "SELECT turn_id FROM btcc_guided_turn_work_bindings
             INDEXED BY idx_btcc_guided_turn_work_history WHERE work_id = ?1",
        )
        .map_err(StorageError::sqlite)?;
    let bound = statement
        .query_map([&work.work_id], |row| row.get(0))
        .map_err(StorageError::sqlite)?;
    for turn in bound {
        turns.push(turn.map_err(StorageError::sqlite)?);
    }
    Ok(steps::withheld(db, viewer, &turns)? || outside_delegation(db, viewer, &work.work_id)?)
}

/// Whether `viewer` did not begin outside while a delegation of this Work took outside content.
fn outside_delegation(db: &Connection, viewer: &str, work_id: &str) -> StorageResult<bool> {
    let viewer_outside = steps::outside_turn_sql("viewer");
    let opened = opened_below_sql("r.child_session_id");
    db.query_row(
        &format!(
            "SELECT NOT {viewer_outside} AND EXISTS(
               SELECT 1 FROM btcc_subsession_delegations INDEXED BY idx_btcc_graph_work
               JOIN btcc_session_relations r USING(relation_id)
               WHERE json_extract(packet_json,'$.parent_work_ref.work_id') = ?2
                 AND (COALESCE(json_extract(packet_json,'$.schedule_run.connector_event'),0) = 1
                   OR COALESCE(json_extract(instruction_run_context_json,'$.connector_event'),0) = 1
                   OR {opened})
             ) FROM btcc_turns viewer WHERE viewer.turn_id = ?1"
        ),
        [viewer, work_id],
        |row| row.get(0),
    )
    .map_err(StorageError::sqlite)
}
