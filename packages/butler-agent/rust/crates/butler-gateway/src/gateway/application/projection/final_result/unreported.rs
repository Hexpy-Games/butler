use rusqlite::{Connection, params};

use super::{FinalApply, FinalCandidate, complete_delivery, has_limitations};
use crate::gateway::application::{
    MaterializedResponderFile, automations, connectors, documents,
    storage::{AppStorageError, CachedSql},
};

pub(super) fn applies(
    db: &Connection,
    input: &FinalCandidate,
    files: &[MaterializedResponderFile],
    ended: bool,
) -> Result<bool, AppStorageError> {
    Ok(!ended
        && input.existing_message_id.is_none()
        && (input.observed_only || input.quiet_run)
        && files.is_empty()
        && input.outputs.is_empty()
        && input.documents.is_empty()
        && input.changed_files.is_empty()
        && input.plan.is_none()
        && !has_limitations(input)
        && !documents::has_deliverable(db, &input.chat_id, input.reply_to_message_id.as_deref())?
        && ((input.observed_only && connectors::nothing_to_tell(db, &input.turn_id)?)
            || (input.quiet_run
                && !butler_core::public_text::trim_js_whitespace(&input.text).is_empty()
                && !input.no_visible_reply
                && input.answer_blocks.is_none()
                && automations::scheduler_started(db, &input.turn_id)?)))
}

pub(in crate::gateway::application::projection) fn was_silent(
    db: &Connection,
    chat_id: &str,
    turn_id: &str,
) -> Result<bool, AppStorageError> {
    Ok(automations::scheduler_started(db, turn_id)?
        && db.query_row_cached(
            "SELECT EXISTS(SELECT 1 FROM turns WHERE id=?1 AND state='delivered'
             AND NOT EXISTS(SELECT 1 FROM app_owned_messages WHERE chat_id=?2 AND turn_id=?1 AND role='assistant'))",
            [turn_id, chat_id],
            |row| row.get::<_, bool>(0),
        ).map_err(AppStorageError::sqlite)?)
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
