//! Read models preserve source order and historical defaults.

mod context;
mod plan_steps;
pub(super) use plan_steps::read as plan_steps;
mod view;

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
    steps::withheld(db, viewer, &turns)
}
