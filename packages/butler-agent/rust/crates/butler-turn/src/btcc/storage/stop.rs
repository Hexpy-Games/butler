use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use super::common::{error, parse_state};
use super::hydration::hydrate_final_payload;
use super::{StorageError, StorageResult};
use crate::btcc::TurnSemanticState;
use crate::btcc::identity::digest;
use crate::btcc::turn::StopPersistenceOutcome;
use crate::btcc::{AlreadyDeliveredOutcome, StorageCode};

struct ControlRow {
    session_id: String,
    semantic_state: String,
    revision: u64,
    execution_fence: u64,
    canonical_message_id: Option<String>,
    final_payload_json: Option<String>,
}

pub(super) fn stop(
    connection: &mut Connection,
    turn_id: &str,
) -> StorageResult<StopPersistenceOutcome> {
    // The read decides the write; a deferred upgrade fails on a concurrent commit instead of waiting.
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(StorageError::sqlite)?;
    let outcome = stop_within(&transaction, turn_id)?;
    transaction.commit().map_err(StorageError::sqlite)?;
    Ok(outcome)
}

/// One Stop inside the caller's IMMEDIATE write transaction: the same CAS and stop record as `stop`.
pub fn stop_within(
    connection: &Connection,
    turn_id: &str,
) -> StorageResult<StopPersistenceOutcome> {
    let turn = connection
        .query_row(
            "SELECT session_id, semantic_state, revision, execution_fence, \
             canonical_assistant_message_id, final_payload_json FROM btcc_turns WHERE turn_id=?1",
            [turn_id],
            |row| {
                Ok(ControlRow {
                    session_id: row.get(0)?,
                    semantic_state: row.get(1)?,
                    revision: row.get(2)?,
                    execution_fence: row.get(3)?,
                    canonical_message_id: row.get(4)?,
                    final_payload_json: row.get(5)?,
                })
            },
        )
        .optional()
        .map_err(StorageError::sqlite)?;
    let request_id = digest(&format!("btcc-stop-request.v1\0{turn_id}"));
    let outcome =
        match turn {
            None => {
                connection.execute(
                "INSERT OR IGNORE INTO btcc_stop_requests (stop_request_id, turn_id, status, \
                 observed_turn_revision, created_at, updated_at) VALUES \
                 (?1, ?2, 'cancelled_before_admission', -1, datetime('now'), datetime('now'))",
                params![request_id, turn_id],
            ).map_err(StorageError::sqlite)?;
                StopPersistenceOutcome::Cancelled
            }
            Some(turn) => persist_existing(connection, turn_id, &request_id, turn)?,
        };
    Ok(outcome)
}

pub(crate) fn close_undeliverable(
    connection: &mut Connection,
    turn_id: &str,
) -> StorageResult<bool> {
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(StorageError::sqlite)?;
    let turn = transaction
        .query_row(
            "SELECT session_id, semantic_state, revision, execution_fence, \
             canonical_assistant_message_id, final_payload_json FROM btcc_turns WHERE turn_id=?1",
            [turn_id],
            |row| {
                Ok(ControlRow {
                    session_id: row.get(0)?,
                    semantic_state: row.get(1)?,
                    revision: row.get(2)?,
                    execution_fence: row.get(3)?,
                    canonical_message_id: row.get(4)?,
                    final_payload_json: row.get(5)?,
                })
            },
        )
        .optional()
        .map_err(StorageError::sqlite)?;
    let Some(turn) = turn.filter(|turn| turn.semantic_state == "delivery_committed") else {
        return Ok(false);
    };
    end_cancelled(&transaction, turn_id, &turn, "delivery_committed")?;
    transaction
        .execute(
            "UPDATE btcc_turns SET final_payload_json=NULL WHERE turn_id=?1",
            [turn_id],
        )
        .map_err(StorageError::sqlite)?;
    close_authority(&transaction, &turn.session_id)?;
    transaction.commit().map_err(StorageError::sqlite)?;
    Ok(true)
}

fn persist_existing(
    connection: &Connection,
    turn_id: &str,
    request_id: &str,
    turn: ControlRow,
) -> StorageResult<StopPersistenceOutcome> {
    let prior: Option<String> = connection
        .query_row(
            "SELECT status FROM btcc_stop_requests WHERE stop_request_id=?1",
            [request_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(StorageError::sqlite)?;
    connection
        .execute(
            "INSERT OR IGNORE INTO btcc_stop_requests (stop_request_id, turn_id, status, \
         observed_turn_revision, created_at, updated_at) VALUES \
         (?1, ?2, 'installed', ?3, datetime('now'), datetime('now'))",
            params![request_id, turn_id, turn.revision],
        )
        .map_err(StorageError::sqlite)?;
    match parse_state(&turn.semantic_state)? {
        TurnSemanticState::Delivered => delivered(connection, turn_id, request_id, turn),
        TurnSemanticState::Cancelled => {
            close_stop(connection, request_id, "already_cancelled", turn.revision)?;
            if prior.as_deref().is_none_or(|status| status == "installed") {
                close_authority(connection, &turn.session_id)?;
            }
            Ok(StopPersistenceOutcome::AlreadyCancelled)
        }
        TurnSemanticState::DeliveryCommitted => {
            close_stop(connection, request_id, "already_finalizing", turn.revision)?;
            Ok(StopPersistenceOutcome::AlreadyFinalizing)
        }
        TurnSemanticState::Admitted => cancel(connection, turn_id, request_id, &turn),
    }
}

fn delivered(
    connection: &Connection,
    turn_id: &str,
    request_id: &str,
    turn: ControlRow,
) -> StorageResult<StopPersistenceOutcome> {
    close_stop(connection, request_id, "already_delivered", turn.revision)?;
    let payload = turn
        .final_payload_json
        .as_deref()
        .map(hydrate_final_payload)
        .transpose()?
        .ok_or_else(|| {
            error(
                StorageCode::StopFinalMissing,
                "Delivered BTCC R3 Turn has no final payload",
            )
        })?;
    let message_id = turn.canonical_message_id.ok_or_else(|| {
        error(
            StorageCode::StopMessageMissing,
            "Delivered BTCC R3 Turn has no canonical message",
        )
    })?;
    Ok(StopPersistenceOutcome::AlreadyDelivered(Box::new(
        AlreadyDeliveredOutcome {
            turn_id: turn_id.to_owned(),
            message_id,
            content: payload.content,
            work_status: payload.work_status,
            accepted_work_result: payload.accepted_work_result,
            runtime_failure: payload.runtime_failure,
            execution_outcome: payload.execution_outcome,
            outputs: payload.outputs,
            documents: payload.documents,
            artifacts: payload.artifacts,
            changed_files: payload.changed_files,
            answer_blocks: payload.answer_blocks,
            plan: payload.plan,
        },
    )))
}

fn cancel(
    connection: &Connection,
    turn_id: &str,
    request_id: &str,
    turn: &ControlRow,
) -> StorageResult<StopPersistenceOutcome> {
    let revision = end_cancelled(connection, turn_id, turn, "admitted")?;
    close_stop(connection, request_id, "cancelled", revision)?;
    close_authority(connection, &turn.session_id)?;
    Ok(StopPersistenceOutcome::Cancelled)
}

fn end_cancelled(
    connection: &Connection,
    turn_id: &str,
    turn: &ControlRow,
    from_state: &str,
) -> StorageResult<u64> {
    let revision = turn.revision.checked_add(1).ok_or_else(|| {
        error(
            StorageCode::TurnRevisionOverflow,
            "BTCC Turn revision overflow",
        )
    })?;
    let changed = connection
        .execute(
            "UPDATE btcc_turns SET semantic_state='cancelled', active_checkpoint_id=NULL, \
         authority_continuation_json=CASE WHEN suspension_reason='authority_pending' \
           THEN authority_continuation_json ELSE NULL END, \
         suspension_reason=NULL, revision=?1, execution_fence=execution_fence+1, \
         final_disposition='cancelled' WHERE turn_id=?2 AND revision=?3 \
         AND semantic_state=?5 AND execution_fence=?4",
            params![
                revision,
                turn_id,
                turn.revision,
                turn.execution_fence,
                from_state
            ],
        )
        .map_err(StorageError::sqlite)?;
    if changed != 1 {
        return Err(error(
            StorageCode::StopCasLost,
            "BTCC R3 Stop lost its Turn CAS",
        ));
    }
    connection
        .execute(
            "UPDATE btcc_checkpoints SET is_active=0, active_claim_id=NULL \
         WHERE turn_id=?1 AND is_active=1",
            [turn_id],
        )
        .map_err(StorageError::sqlite)?;
    connection
        .execute(
            "UPDATE btcc_state_claims SET status='revoked' WHERE turn_id=?1 AND status='active'",
            [turn_id],
        )
        .map_err(StorageError::sqlite)?;
    Ok(revision)
}

fn close_stop(
    connection: &Connection,
    request_id: &str,
    status: &str,
    revision: u64,
) -> StorageResult<()> {
    connection
        .execute(
            "UPDATE btcc_stop_requests SET status=?1, observed_turn_revision=?2, \
         updated_at=datetime('now') WHERE stop_request_id=?3",
            params![status, revision, request_id],
        )
        .map_err(StorageError::sqlite)?;
    Ok(())
}

fn close_authority(connection: &Connection, session_id: &str) -> StorageResult<()> {
    let now: String = connection
        .query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ','now')", [], |row| {
            row.get(0)
        })
        .map_err(StorageError::sqlite)?;
    super::authority::close_pending_self_session_requests(
        connection,
        session_id,
        "session_cancelled",
        &now,
    )?;
    Ok(())
}
