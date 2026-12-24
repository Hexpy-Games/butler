use rusqlite::{Connection, OptionalExtension, params};

use super::{FinalApply, FinalCandidate, staging};
use crate::gateway::application::{
    queue::{self, QueuedTurnClaimStatus},
    read_model,
    storage::{AppStorageCode, AppStorageError},
};

pub(super) enum Gate {
    Retire,
    Apply { ended: bool, current: bool },
}

/// A clear can move a turn while its answer is prepared; the next pass
/// projects it into the archive. A turn without a row passes.
pub(in super::super) fn check_owner(
    db: &Connection,
    turn: &str,
    chat: &str,
) -> Result<(), AppStorageError> {
    let owner = db
        .query_row("SELECT chat_id FROM turns WHERE id=?1", [turn], |row| {
            row.get::<_, String>(0)
        })
        .optional()
        .map_err(AppStorageError::sqlite)?;
    if owner.is_some_and(|owner| owner != chat) {
        return Err(AppStorageError::new(
            AppStorageCode::AppStagedOutboundIdentityConflict,
            "Transport staged outbound identity conflict",
        ));
    }
    Ok(())
}

pub(super) fn gate(tx: &Connection, input: &FinalCandidate) -> Result<Gate, AppStorageError> {
    if staging::projected(tx, &input.action_id)? {
        return Ok(Gate::Retire);
    }
    check_owner(tx, &input.turn_id, &input.chat_id)?;
    let mut status = queue::claim_status(
        tx,
        &input.chat_id,
        &input.turn_id,
        input.claim_id.as_deref(),
    )?;
    if status == QueuedTurnClaimStatus::Stale
        && input.processed_claim_verified
        && let (Some(claim), Some(reply_to)) = (
            input.claim_id.as_deref(),
            input.reply_to_message_id.as_deref(),
        )
        && queue::restore_delivered_claim(tx, &input.chat_id, &input.turn_id, claim, reply_to)?
    {
        status = QueuedTurnClaimStatus::Current;
    }
    if status == QueuedTurnClaimStatus::Stale {
        return Ok(Gate::Retire);
    }
    if status == QueuedTurnClaimStatus::Current
        && !queue::fence(
            tx,
            &input.chat_id,
            &input.turn_id,
            input.claim_id.as_deref().unwrap_or(""),
        )?
    {
        return Ok(Gate::Retire);
    }
    let ended: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM turns WHERE id=?1 AND state IN ('cancelled','failed','runtime_fault'))",
            [&input.turn_id],
            |row| row.get(0),
        )
        .map_err(AppStorageError::sqlite)?;
    if ended {
        if input.existing_message_id.is_none()
            && tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM app_general_history WHERE archive_id=?1)",
                    [&input.chat_id],
                    |row| row.get::<_, bool>(0),
                )
                .map_err(AppStorageError::sqlite)?
        {
            return Ok(Gate::Retire);
        }
    } else if status == QueuedTurnClaimStatus::Terminal {
        return Ok(Gate::Retire);
    }
    Ok(Gate::Apply {
        ended,
        current: status == QueuedTurnClaimStatus::Current,
    })
}

pub(super) fn retire(
    tx: rusqlite::Savepoint<'_>,
    input: &FinalCandidate,
    apply: &FinalApply<'_>,
) -> Result<bool, AppStorageError> {
    staging::retire(&tx, &input.action_id, &input.chat_id)?;
    if let Some(checkpoint) = apply.checkpoint {
        super::super::checkpoint::save(&tx, checkpoint, apply.now)?;
    }
    tx.commit().map_err(AppStorageError::sqlite)?;
    Ok(false)
}

pub(super) fn message_event(
    db: &Connection,
    chat_id: &str,
    message_id: &str,
) -> Result<Option<crate::gateway::protocol::MessageRecord>, AppStorageError> {
    let rowid: u64 = db
        .query_row(
            "SELECT rowid FROM messages WHERE id=?1",
            params![message_id],
            |row| row.get(0),
        )
        .map_err(AppStorageError::sqlite)?;
    Ok(
        read_model::list_message_page(db, chat_id, Some(rowid - 1), None, 1)?
            .view
            .messages
            .into_iter()
            .find(|row| row.id == message_id),
    )
}
