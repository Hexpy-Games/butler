use rusqlite::{Connection, params};

use super::{FinalApply, FinalCandidate, complete_delivery, has_limitations};
use crate::gateway::application::{
    MaterializedResponderFile, connectors, documents, storage::AppStorageError,
};

pub(super) fn applies(
    db: &Connection,
    input: &FinalCandidate,
    files: &[MaterializedResponderFile],
    ended: bool,
) -> Result<bool, AppStorageError> {
    Ok(!ended
        && input.existing_message_id.is_none()
        && input.observed_only
        && files.is_empty()
        && input.outputs.is_empty()
        && input.documents.is_empty()
        && input.changed_files.is_empty()
        && input.plan.is_none()
        && !has_limitations(input)
        && !documents::has_deliverable(db, &input.chat_id, input.reply_to_message_id.as_deref())?
        && connectors::nothing_to_tell(db, &input.turn_id)?)
}

pub(super) fn project(
    tx: &Connection,
    input: &FinalCandidate,
    apply: &FinalApply<'_>,
) -> Result<(), AppStorageError> {
    tx.execute(
        "UPDATE turns SET state='delivered',safe_status_label='Delivered',safe_error_code=NULL,retryable=0,cancellable=0,quiet=1,updated_at=?1 WHERE id=?2",
        params![apply.now, input.turn_id],
    ).map_err(AppStorageError::sqlite)?;
    complete_delivery(tx, input, apply, None)
}
