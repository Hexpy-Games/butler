//! Read models preserve source order and historical defaults.

mod context;
mod plan_steps;
pub(super) use plan_steps::read as plan_steps;
mod view;

use butler_canon::store::{opened_below_sql, outside_text_below_sql, outside_text_test_sql};
use rusqlite::{Connection, params};

use crate::btcc::storage::tool_journal::{AskedBy, asked_by};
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

/// Whether the Work holds outside text for a viewer that did not begin outside.
/// A later record can carry earlier text over, so every bound turn counts.
/// A turn the user asked for reads records of such turns as before. Any other turn
/// counts their records as outside text if they opened outside content.
pub(super) fn withheld(
    db: &Connection,
    viewer: &str,
    work: &WorkView,
) -> StorageResult<(bool, bool)> {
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
    if steps::withheld(db, viewer, &turns)?
        || outside_delegation(db, viewer, &work.work_id)?
        || opened_for_user(db, &turns, &work.work_id)? && viewer_marks(db, viewer)?
    {
        return Ok((true, false));
    }
    let below = outside_text_below_sql("r.child_session_id");
    let test = outside_text_test_sql(
        &format!(
            "EXISTS(
        SELECT 1 FROM btcc_subsession_delegations INDEXED BY idx_btcc_graph_work
        JOIN btcc_session_relations r USING(relation_id)
        WHERE json_extract(packet_json,'$.parent_work_ref.work_id')=?2 AND {below}
    )"
        ),
        "viewer",
    );
    let delegated = db
        .query_row(
            &format!("SELECT {test} FROM btcc_turns viewer WHERE viewer.turn_id=?1"),
            [viewer, &work.work_id],
            |row| row.get::<_, bool>(0),
        )
        .map_err(StorageError::sqlite)?;
    if delegated || steps::text_withheld(db, viewer, &turns)? {
        return Ok((false, true));
    }
    let missing = outside_text_test_sql(
        "EXISTS(SELECT 1 FROM json_each(?2) id
                WHERE NOT EXISTS(SELECT 1 FROM btcc_turns WHERE turn_id=id.value))",
        "viewer",
    );
    let turns = serde_json::to_string(&turns).map_err(|source| {
        StorageError::new(
            StorageCode::DurableWorkSerializationFailed,
            source.to_string(),
        )
        .with_source(source)
    })?;
    let missing: bool = db
        .query_row(
            &format!("SELECT {missing} FROM btcc_turns viewer WHERE viewer.turn_id=?1"),
            params![viewer, turns],
            |row| row.get(0),
        )
        .map_err(StorageError::sqlite)?;
    Ok((false, missing && viewer_marks(db, viewer)?))
}

fn opened_for_user(db: &Connection, turns: &[String], work_id: &str) -> StorageResult<bool> {
    let turns = serde_json::to_string(turns).map_err(|source| {
        StorageError::new(
            StorageCode::DurableWorkSerializationFailed,
            source.to_string(),
        )
        .with_source(source)
    })?;
    let opened = opened_below_sql("r.child_session_id", "openedForUser");
    db.query_row(
        &format!(
            "SELECT EXISTS(
               SELECT 1 FROM btcc_turns WHERE turn_id IN (SELECT value FROM json_each(?1))
                 AND json_extract(context_json,'$.openedForUser') = 1
             ) OR EXISTS(
               SELECT 1 FROM btcc_subsession_delegations INDEXED BY idx_btcc_graph_work
               JOIN btcc_session_relations r USING(relation_id)
               WHERE json_extract(packet_json,'$.parent_work_ref.work_id') = ?2 AND {opened}
             )"
        ),
        params![turns, work_id],
        |row| row.get(0),
    )
    .map_err(StorageError::sqlite)
}

/// Whether this viewer marks text that counts as outside only for turns the user did not ask for.
pub(in crate::btcc::storage) fn viewer_marks(db: &Connection, viewer: &str) -> StorageResult<bool> {
    let viewer_outside = steps::outside_turn_sql("viewer");
    let outside: bool = db
        .query_row(
            &format!("SELECT {viewer_outside} FROM btcc_turns viewer WHERE viewer.turn_id = ?1"),
            [viewer],
            |row| row.get(0),
        )
        .map_err(StorageError::sqlite)?;
    Ok(!outside && asked_by(db, viewer)? != AskedBy::User)
}

/// Whether `viewer` did not begin outside while a delegation of this Work took outside content.
fn outside_delegation(db: &Connection, viewer: &str, work_id: &str) -> StorageResult<bool> {
    let viewer_outside = steps::outside_turn_sql("viewer");
    let opened = opened_below_sql("r.child_session_id", "openedOutside");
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
