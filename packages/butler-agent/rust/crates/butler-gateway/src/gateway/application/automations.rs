//! Persisted App automations, dispatch, and bounded lifecycle ownership.

mod attention;
mod contracts;
mod dispatch;
mod holds;
pub(super) mod model_edit;
mod occurrence;
mod owner;
pub(super) mod records;
mod scheduler;
mod store;
pub(super) mod timing;

pub(crate) use contracts::*;
pub(crate) use owner::AutomationRunOwner;
pub(crate) use scheduler::AutomationScheduler;
pub(crate) use scheduler::signals;
#[cfg(feature = "e2e-fixtures")]
pub(crate) use scheduler::{dispatch_attempt_count, next_due_read_count};

pub(in crate::gateway::application) use holds::settle_queued_run;
pub(super) use store::read_targets;

pub(super) fn scheduler_started(
    db: &rusqlite::Connection,
    turn_id: &str,
) -> Result<bool, super::storage::AppStorageError> {
    use super::storage::{AppStorageError, CachedSql};
    db.query_row_cached(
        "SELECT EXISTS(SELECT 1 FROM turns WHERE id=?1 AND attempt=1
         AND CASE WHEN json_valid(execution_controls_json)
                  THEN json_extract(execution_controls_json,'$.schedule_run.scheduled_at') END IS NOT NULL)",
        [turn_id],
        |row| row.get(0),
    )
    .map_err(AppStorageError::sqlite)
}
