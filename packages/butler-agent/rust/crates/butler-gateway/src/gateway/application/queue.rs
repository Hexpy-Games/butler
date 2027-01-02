//! Durable App admission queue and exact-claim transitions.

mod pause;
use crate::gateway::InputOrigin;
pub(super) use pause::{pause, resume, send_first, stop_id};
use rusqlite::{Connection, OptionalExtension, params};

use super::{
    events,
    events::EventSubscribers,
    service,
    storage::{AppStorageError, CachedSql},
};
use crate::gateway::application::storage::AppStorageCode;

pub(super) const SESSION_QUEUE_LEASE_MILLIS: i64 = 60_000;

#[derive(Clone, Debug)]
pub(super) struct QueueReservation {
    pub origin: InputOrigin,
    pub id: String,
    pub chat_id: String,
    pub text: String,
    pub client_message_id: String,
    pub input_identity_digest: String,
    pub control_resolution_json: String,
    pub controls_json: String,
    pub attachments_json: String,
    pub content_parts_json: Option<String>,
    pub project_source_refs_json: String,
    /// Hook output for this message's turn; it never changes the message itself.
    pub hook_context_json: Option<String>,
    pub created_at: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct QueueClaim {
    pub queued_message_id: String,
    pub chat_id: String,
    pub claim_id: String,
    pub claim_owner: String,
    pub lease_expires_at: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum QueuedTurnClaimStatus {
    Unlinked,
    Current,
    Terminal,
    Stale,
}

pub(super) fn existing_control_resolution(
    connection: &Connection,
    chat_id: &str,
    client_message_id: &str,
    input_identity_digest: &str,
) -> Result<Option<String>, AppStorageError> {
    let existing = connection
        .query_row_cached(
            "SELECT input_identity_digest,control_resolution_json FROM session_queued_messages \
             WHERE chat_id=?1 AND client_message_id=?2",
            params![chat_id, client_message_id],
            |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                ))
            },
        )
        .optional()
        .map_err(AppStorageError::sqlite)?;
    let Some((digest, resolution)) = existing else {
        return Ok(None);
    };
    if digest.as_deref() != Some(input_identity_digest) {
        return Err(AppStorageError::new(
            AppStorageCode::QueuedMessageIdentityConflict,
            "This client message id was already accepted with different input.",
        ));
    }
    resolution.map(Some).ok_or_else(|| {
        AppStorageError::new(
            AppStorageCode::TurnControlResolutionInvalid,
            "Turn controls are unavailable.",
        )
    })
}

pub(super) fn reserve(
    connection: &Connection,
    subscribers: &EventSubscribers,
    input: &QueueReservation,
) -> Result<bool, AppStorageError> {
    let existing = connection
        .query_row_cached(
            "SELECT input_identity_digest FROM session_queued_messages \
             WHERE chat_id = ?1 AND client_message_id = ?2",
            params![input.chat_id, input.client_message_id],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()
        .map_err(AppStorageError::sqlite)?;
    if let Some(existing_digest) = existing {
        if existing_digest.as_deref() == Some(input.input_identity_digest.as_str()) {
            return Ok(false);
        }
        return Err(AppStorageError::new(
            AppStorageCode::QueuedMessageIdentityConflict,
            "This client message id was already accepted with different input.",
        ));
    }
    let pending = connection
        .query_row_cached(
            "SELECT EXISTS(SELECT 1 FROM app_pending_chats WHERE chat_id=?1)",
            [&input.chat_id],
            |row| row.get::<_, bool>(0),
        )
        .map_err(AppStorageError::sqlite)?;
    if pending {
        return Err(AppStorageError::new(
            AppStorageCode::SessionImportPending,
            "Conversation is pending.",
        ));
    }
    connection
        .execute_cached(
            "INSERT INTO session_queued_messages (\
               id, chat_id, text, client_message_id, input_identity_digest, \
               control_resolution_json, controls_json, attachments_json, content_parts_json, \
               project_source_refs_json, state, safe_error_code, dispatched_message_id, turn_id, \
               claim_id, claim_owner, claimed_at, lease_expires_at, terminal_result_message_id, \
               created_at, updated_at, hook_context_json, app_posted\
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,'queued',NULL,NULL,NULL,NULL,NULL,NULL,NULL,NULL,?11,?11,?12,?13)",
            params![
                input.id,
                input.chat_id,
                input.text,
                input.client_message_id,
                input.input_identity_digest,
                input.control_resolution_json,
                input.controls_json,
                input.attachments_json,
                input.content_parts_json,
                input.project_source_refs_json,
                input.created_at,
                input.hook_context_json,
                input.origin != InputOrigin::User,
            ],
        )
        .map_err(AppStorageError::sqlite)?;
    // The user's own new input resumes a queue paused by Stop and closes the
    // retry window of turns interrupted before it; anything the App posts waits for it.
    if input.origin == InputOrigin::User {
        resume(connection, &input.chat_id)?;
        super::retry::close_interrupted(
            connection,
            subscribers,
            &input.chat_id,
            &input.created_at,
        )?;
    }
    Ok(true)
}

/// Whether a claim waits for the messages queued before it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ClaimOrder {
    /// After a Stop the user's rows first (`ahead`), then results, FIFO
    /// within each kind.
    Fifo,
    /// A retry runs its earlier turn again now.
    Immediate,
}

pub(super) const CLAIM_SQL: &str =
    "UPDATE session_queued_messages SET state='dispatching', claim_id=?1, \
               claim_owner=?2, claimed_at=?3, lease_expires_at=?4, updated_at=?3 \
             WHERE id=?5 AND chat_id=?6 AND state='queued'
               AND NOT EXISTS (SELECT 1 FROM session_queue_pauses p WHERE p.chat_id=?6)
               AND NOT EXISTS (SELECT 1 FROM app_session_deferred_actions d
                 JOIN turns r ON r.id=d.turn_id WHERE d.chat_id=?6 AND r.state='delivered')
               AND (json_type(control_resolution_json,'$.subsession_result') IS 'object'
                    OR NOT EXISTS (SELECT 1 FROM app_initiated_messages i WHERE i.chat_id=?6 AND i.kind='work_result' AND i.state='held' AND i.posting=1))
               AND NOT EXISTS (SELECT 1 FROM session_queued_messages active
                 WHERE active.chat_id=?6 AND active.state='dispatching')
               AND (?7=0 OR id=(SELECT next.id FROM session_queued_messages next
                 WHERE next.chat_id=?6 AND next.state='queued'
                 ORDER BY next.ahead DESC,CASE WHEN json_valid(next.control_resolution_json)
                   THEN json_type(next.control_resolution_json,'$.subsession_result') IS 'object'
                   ELSE 0 END DESC,next.rowid LIMIT 1))";

/// Claims a queued message for dispatch when nothing in its session is
/// dispatching and, for a FIFO claim, no result or older peer waits.
pub(super) fn claim(
    connection: &Connection,
    claim: &QueueClaim,
    order: ClaimOrder,
    claimed_at: &str,
    subscribers: &EventSubscribers,
) -> Result<Option<QueueClaim>, AppStorageError> {
    let changed = connection
        .execute_cached(
            CLAIM_SQL,
            params![
                claim.claim_id,
                claim.claim_owner,
                claimed_at,
                claim.lease_expires_at,
                claim.queued_message_id,
                claim.chat_id,
                order == ClaimOrder::Fifo
            ],
        )
        .map_err(AppStorageError::sqlite)?;
    if changed == 1 {
        events::append(
            connection,
            subscribers,
            "session_queue.changed",
            None,
            service::map(&serde_json::json!({
                "session_id":claim.chat_id,
                "queued_message_id":claim.queued_message_id,
                "action":"dispatching",
                "lease_expires_at":claim.lease_expires_at
            }))?,
            claimed_at,
        )?;
    }
    Ok((changed == 1).then(|| claim.clone()))
}

pub(super) fn link_dispatch(
    connection: &Connection,
    claim: &QueueClaim,
    message_id: &str,
    turn_id: &str,
    updated_at: &str,
) -> Result<bool, AppStorageError> {
    let changed = connection
        .execute_cached(
            "UPDATE session_queued_messages SET dispatched_message_id=?1, turn_id=?2, updated_at=?3 \
             WHERE id=?4 AND chat_id=?5 AND state='dispatching' AND claim_id=?6",
            params![
                message_id,
                turn_id,
                updated_at,
                claim.queued_message_id,
                claim.chat_id,
                claim.claim_id
            ],
        )
        .map_err(AppStorageError::sqlite)?;
    Ok(changed == 1)
}

pub(super) fn claim_status(
    connection: &Connection,
    chat_id: &str,
    turn_id: &str,
    claim_id: Option<&str>,
) -> Result<QueuedTurnClaimStatus, AppStorageError> {
    let row = connection
        .query_row_cached(
            "SELECT state, claim_id FROM session_queued_messages \
             WHERE chat_id=?1 AND turn_id=?2 ORDER BY rowid DESC LIMIT 1",
            params![chat_id, turn_id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
        )
        .optional()
        .map_err(AppStorageError::sqlite)?;
    Ok(match row {
        None => QueuedTurnClaimStatus::Unlinked,
        Some((state, _)) if matches!(state.as_str(), "dispatched" | "failed") => {
            QueuedTurnClaimStatus::Terminal
        }
        Some((state, current))
            if state == "dispatching"
                && current.as_deref().is_some_and(|id| Some(id) == claim_id) =>
        {
            QueuedTurnClaimStatus::Current
        }
        Some(_) => QueuedTurnClaimStatus::Stale,
    })
}

pub(super) fn fence(
    connection: &Connection,
    chat_id: &str,
    turn_id: &str,
    claim_id: &str,
) -> Result<bool, AppStorageError> {
    connection
        .execute_cached(
            "UPDATE session_queued_messages SET updated_at=updated_at \
             WHERE chat_id=?1 AND turn_id=?2 AND state='dispatching' AND claim_id=?3",
            params![chat_id, turn_id, claim_id],
        )
        .map(|changed| changed == 1)
        .map_err(AppStorageError::sqlite)
}

/// Restore only a claim whose already-delivered final result survived lease recovery.
/// The recovery event and unchanged timestamp prove that the queued input has not
/// been edited, cancelled, or claimed again since the original dispatch.
/// Which terminal outbound restores a claim the App recovered.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ClaimRestore {
    /// A delivered final result of a turn that is still thinking.
    DeliveredFinal,
    /// A crash interruption report of a turn in any running state
    /// (accepted, thinking or retrying).
    Interruption,
}

/// Restores the recovered claim a delivered final result settles.
pub(super) fn restore_delivered_claim(
    connection: &Connection,
    chat_id: &str,
    turn_id: &str,
    original_claim: &str,
    reply_to_message_id: &str,
) -> Result<bool, AppStorageError> {
    restore_claim(
        connection,
        chat_id,
        turn_id,
        original_claim,
        reply_to_message_id,
        ClaimRestore::DeliveredFinal,
    )
}

/// Restores the recovered claim a crash interruption report settles.
pub(super) fn restore_interrupted_claim(
    connection: &Connection,
    chat_id: &str,
    turn_id: &str,
    original_claim: &str,
    reply_to_message_id: &str,
) -> Result<bool, AppStorageError> {
    restore_claim(
        connection,
        chat_id,
        turn_id,
        original_claim,
        reply_to_message_id,
        ClaimRestore::Interruption,
    )
}

/// Recovered claims a delivered or interrupted turn settles. `e.turn_id<>''`
/// makes the partial `events_turn_id_idx` applicable.
pub(super) const RESTORE_CLAIM_SQL: &str = "UPDATE session_queued_messages SET state='dispatching',claim_id=?1 \
     WHERE chat_id=?2 AND turn_id=?3 AND state='queued' AND claim_id IS NULL \
       AND claim_owner IS NULL AND lease_expires_at IS NULL \
       AND terminal_result_message_id IS NULL AND dispatched_message_id=?4 \
       AND EXISTS (SELECT 1 FROM turns t JOIN app_owned_messages m ON m.id=t.user_message_id \
         WHERE t.id=?3 AND t.chat_id=?2 \
           AND (t.state='thinking' OR (?5=1 AND t.state IN ('accepted','retrying'))) \
           AND m.id=?4 AND m.chat_id=?2 AND m.role='user' AND m.status='sent') \
       AND EXISTS (SELECT 1 FROM events e \
         WHERE e.turn_id=?3 AND e.turn_id<>'' AND e.type='session_queue.changed' \
           AND e.created_at=session_queued_messages.updated_at \
           AND json_extract(e.payload_json,'$.queued_message_id')=session_queued_messages.id \
           AND json_extract(e.payload_json,'$.action')='recovered' \
           AND json_extract(e.payload_json,'$.recovery_reason')='dispatch_lease_expired')";

fn restore_claim(
    connection: &Connection,
    chat_id: &str,
    turn_id: &str,
    original_claim: &str,
    reply_to_message_id: &str,
    restore: ClaimRestore,
) -> Result<bool, AppStorageError> {
    let changed = connection
        .execute_cached(
            RESTORE_CLAIM_SQL,
            params![
                original_claim,
                chat_id,
                turn_id,
                reply_to_message_id,
                restore == ClaimRestore::Interruption
            ],
        )
        .map_err(AppStorageError::sqlite)?;
    if changed == 1 {
        let content_matches: bool = connection
            .query_row_cached(
                "SELECT m.text=q.text AND m.content_parts_json IS q.content_parts_json \
             FROM session_queued_messages q JOIN app_owned_messages m ON m.id=q.dispatched_message_id \
             WHERE q.chat_id=?1 AND q.turn_id=?2 AND q.claim_id=?3",
                params![chat_id, turn_id, original_claim],
                |row| row.get(0),
            )
            .map_err(AppStorageError::sqlite)?;
        if !content_matches {
            butler_core::diagnostic!(
                "warning: recovered queue content mismatch for turn {turn_id}"
            );
        }
    }
    Ok(changed == 1)
}

/// Ends the queued input of a turn whose Stop BTCC confirmed when no claim of
/// it settles that input: recovered (`queued`) or claimed again after the
/// Stop. The turn never runs, so the input never dispatches again.
pub(super) fn settle_stopped(
    connection: &Connection,
    subscribers: &EventSubscribers,
    chat_id: &str,
    turn_id: &str,
    updated_at: &str,
) -> Result<bool, AppStorageError> {
    let queued = connection
        .query_row_cached(
            "SELECT id FROM session_queued_messages WHERE chat_id=?1 AND turn_id=?2 \
             AND state IN ('queued','dispatching') ORDER BY rowid DESC LIMIT 1",
            params![chat_id, turn_id],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(AppStorageError::sqlite)?;
    let Some(queued) = queued else {
        return Ok(false);
    };
    connection
        .execute_cached(
            "UPDATE session_queued_messages SET state='failed', safe_error_code='turn_cancelled', \
               claim_id=NULL, claim_owner=NULL, claimed_at=NULL, lease_expires_at=NULL, \
               updated_at=?1 WHERE id=?2",
            params![updated_at, queued],
        )
        .map_err(AppStorageError::sqlite)?;
    events::append(
        connection,
        subscribers,
        "session_queue.changed",
        Some(turn_id),
        service::map(&serde_json::json!({
            "session_id":chat_id,"turn_id":turn_id,"queued_message_id":queued,
            "action":"failed","safe_error_code":"turn_cancelled"
        }))?,
        updated_at,
    )?;
    Ok(true)
}

pub(super) fn settle(
    connection: &Connection,
    chat_id: &str,
    turn_id: &str,
    claim_id: &str,
    result_message_id: Option<&str>,
    safe_error_code: Option<&str>,
    updated_at: &str,
) -> Result<bool, AppStorageError> {
    let state = if safe_error_code.is_some() {
        "failed"
    } else {
        "dispatched"
    };
    connection
        .execute_cached(
            "UPDATE session_queued_messages SET state=?1, terminal_result_message_id=?2, \
               safe_error_code=?3, claim_id=NULL, claim_owner=NULL, claimed_at=NULL, \
               lease_expires_at=NULL, updated_at=?4 \
             WHERE chat_id=?5 AND turn_id=?6 AND state='dispatching' AND claim_id=?7",
            params![
                state,
                result_message_id,
                safe_error_code,
                updated_at,
                chat_id,
                turn_id,
                claim_id
            ],
        )
        .map(|changed| changed == 1)
        .map_err(AppStorageError::sqlite)
}
