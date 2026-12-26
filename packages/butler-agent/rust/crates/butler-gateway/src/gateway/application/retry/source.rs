//! Canonical retry eligibility and source-message snapshots.

use rusqlite::{Connection, OptionalExtension, params};
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::{AppStorageError, execution_controls_error, not_retryable_error, queue_snapshot_error};
use crate::gateway::InputOrigin;
use crate::gateway::application::{
    initiated::{command_event, schedule_now},
    storage::AppStorageCode,
};
use butler_core::public_text::sanitize_public_text;
use butler_turn::btcc::{
    AccessMode, ControlResolution, ExecutionControls, ScheduleBrowserOptions, ScheduleRunContext,
    SubsessionResultContext, VerifiedExecutionControls,
};

pub(super) struct RetrySnapshot {
    pub turn_id: String,
    pub chat_id: String,
    pub user_message_id: String,
    pub text: String,
    pub attempt: u64,
    pub execution_controls_json: String,
    pub control_resolution_json: String,
    pub controls_json: String,
    pub attachments_json: String,
    pub content_parts_json: Option<String>,
    pub project_source_refs_json: String,
    pub hook_context_json: Option<String>,
    pub input_identity_digest: String,
}

/// The queue row a retry dispatches: the turn's snapshotted input under a
/// client id of the next attempt.
pub(super) fn reservation(
    snapshot: &RetrySnapshot,
    queue_id: &str,
    now: &str,
) -> crate::gateway::application::queue::QueueReservation {
    crate::gateway::application::queue::QueueReservation {
        origin: InputOrigin::User,
        id: queue_id.to_owned(),
        chat_id: snapshot.chat_id.clone(),
        text: snapshot.text.clone(),
        client_message_id: format!(
            "retry-{}-{}",
            snapshot.turn_id,
            snapshot.attempt.saturating_add(1)
        ),
        input_identity_digest: snapshot.input_identity_digest.clone(),
        control_resolution_json: snapshot.control_resolution_json.clone(),
        controls_json: snapshot.controls_json.clone(),
        attachments_json: snapshot.attachments_json.clone(),
        content_parts_json: snapshot.content_parts_json.clone(),
        project_source_refs_json: snapshot.project_source_refs_json.clone(),
        hook_context_json: snapshot.hook_context_json.clone(),
        created_at: now.to_owned(),
    }
}

pub(super) struct CurrentControlsRetrySource {
    pub chat_id: String,
    pub user_message_id: String,
    pub text: String,
    pub attachment_ids: Vec<String>,
    /// Set when the source turn reports a steward result: the fresh turn is
    /// model input too and must stay off the chat.
    pub subsession_result: Option<SubsessionResultContext>,
    /// Set when a command event or a schedule run started the source turn: the
    /// access the retry may have, and that run.
    pub run_limits: Option<(AccessMode, Option<ScheduleRunContext>)>,
    /// The source turn's plan mode; the other controls are the current ones.
    pub plan_mode: Option<bool>,
}

pub(super) fn retry_snapshot(
    db: &Connection,
    turn_id: &str,
) -> Result<RetrySnapshot, AppStorageError> {
    let turn = db
        .query_row(
            "SELECT chat_id,user_message_id,state,retryable,attempt,execution_controls_json,\
             safe_error_code FROM turns WHERE id=?1",
            [turn_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, u64>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                ))
            },
        )
        .optional()
        .map_err(AppStorageError::sqlite)?
        .ok_or_else(|| AppStorageError::new(AppStorageCode::TurnNotFound, "Turn not found."))?;
    ensure_resume_retryable(db, turn_id, &turn.2, turn.3, turn.6.as_deref())?;
    let user_message_id = turn.1.ok_or_else(|| {
        AppStorageError::new(
            AppStorageCode::TurnMissingUserMessage,
            "Turn cannot be retried.",
        )
    })?;
    let (message_chat, message_turn, role, text): (String, Option<String>, String, String) = db
        .query_row(
            "SELECT chat_id,turn_id,role,text FROM app_owned_messages WHERE id=?1",
            [&user_message_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()
        .map_err(AppStorageError::sqlite)?
        .ok_or_else(|| {
            AppStorageError::new(
                AppStorageCode::TurnMissingUserMessage,
                "Turn cannot be retried.",
            )
        })?;
    if message_chat != turn.0 || message_turn.as_deref() != Some(turn_id) || role != "user" {
        return Err(AppStorageError::new(
            AppStorageCode::TurnMissingUserMessage,
            "Turn cannot be retried.",
        ));
    }
    let queue = db
        .query_row(
            "SELECT text,input_identity_digest,control_resolution_json,controls_json,\
             attachments_json,content_parts_json,COALESCE(project_source_refs_json,'[]'),\
             dispatched_message_id,state,hook_context_json FROM session_queued_messages \
             WHERE chat_id=?1 AND turn_id=?2 ORDER BY rowid DESC LIMIT 1",
            params![turn.0, turn_id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, Option<String>>(9)?,
                ))
            },
        )
        .optional()
        .map_err(AppStorageError::sqlite)?
        .ok_or_else(queue_snapshot_error)?;
    if queue.0 != text {
        butler_core::diagnostic!("warning: retry source content mismatch for turn {turn_id}");
    }
    if queue.7.as_deref() != Some(user_message_id.as_str()) || queue.8 == "dispatching" {
        return Err(queue_snapshot_error());
    }
    let control_resolution_json = queue.2.ok_or_else(queue_snapshot_error)?;
    let controls_json = queue.3;
    ensure_json_array(&queue.4)?;
    ensure_json_array(&queue.6)?;
    let execution_controls_json = turn.5.ok_or_else(execution_controls_error)?;
    let input_identity_digest = queue
        .1
        .unwrap_or_else(|| format!("retry:{turn_id}:{}", turn.4.saturating_add(1)));
    Ok(RetrySnapshot {
        turn_id: turn_id.to_owned(),
        chat_id: turn.0,
        user_message_id,
        text,
        attempt: turn.4,
        execution_controls_json,
        control_resolution_json,
        controls_json,
        attachments_json: queue.4,
        content_parts_json: queue.5,
        project_source_refs_json: queue.6,
        hook_context_json: queue.9,
        input_identity_digest,
    })
}

fn ensure_json_array(json: &str) -> Result<(), AppStorageError> {
    let value: Value =
        serde_json::from_str(json).map_err(|source| queue_snapshot_error().with_source(source))?;
    if value.is_array() {
        Ok(())
    } else {
        Err(queue_snapshot_error())
    }
}

pub(super) fn verified_execution_controls(
    snapshot: &RetrySnapshot,
) -> Result<(VerifiedExecutionControls, ControlResolution), AppStorageError> {
    let execution_controls: ExecutionControls =
        serde_json::from_str(&snapshot.execution_controls_json)
            .map_err(|source| execution_controls_error().with_source(source))?;
    let verified = execution_controls
        .verify()
        .map_err(|source| execution_controls_error().with_source(source))?;
    if verified.turn_id != snapshot.turn_id || verified.session_id != snapshot.chat_id {
        return Err(execution_controls_error());
    }
    let controls = super::settings::resolution_from_persisted(&snapshot.control_resolution_json)
        .map_err(|source| queue_snapshot_error().with_source(source))?;
    Ok((verified, controls))
}

pub(super) fn current_controls_retry_source(
    db: &Connection,
    turn_id: &str,
) -> Result<CurrentControlsRetrySource, AppStorageError> {
    let (chat_id, user_message_id, state, retryable_flag, code): (
        String,
        Option<String>,
        String,
        i64,
        Option<String>,
    ) = db
        .query_row(
            "SELECT chat_id,user_message_id,state,retryable,safe_error_code FROM turns WHERE id=?1",
            [turn_id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .optional()
        .map_err(AppStorageError::sqlite)?
        .ok_or_else(|| AppStorageError::new(AppStorageCode::TurnNotFound, "Turn not found."))?;
    ensure_current_retryable(db, turn_id, &state, retryable_flag, code.as_deref())?;
    let user_message_id = user_message_id.ok_or_else(|| {
        AppStorageError::new(
            AppStorageCode::TurnMissingUserMessage,
            "Turn cannot be retried.",
        )
    })?;
    let (message_chat, message_turn, role, text): (String, Option<String>, String, String) = db
        .query_row(
            "SELECT chat_id,turn_id,role,text FROM app_owned_messages WHERE id=?1",
            [&user_message_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()
        .map_err(AppStorageError::sqlite)?
        .ok_or_else(|| {
            AppStorageError::new(
                AppStorageCode::TurnMissingUserMessage,
                "Turn cannot be retried.",
            )
        })?;
    if message_chat != chat_id || message_turn.as_deref() != Some(turn_id) || role != "user" {
        return Err(AppStorageError::new(
            AppStorageCode::TurnMissingUserMessage,
            "Turn cannot be retried.",
        ));
    }
    let mut statement = db
        .prepare(
            "SELECT a.file_id FROM message_attachments a JOIN message_files f ON f.id=a.file_id \
             WHERE a.message_id=?1 ORDER BY a.position",
        )
        .map_err(AppStorageError::sqlite)?;
    let attachment_ids = statement
        .query_map([&user_message_id], |row| row.get::<_, String>(0))
        .map_err(AppStorageError::sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(AppStorageError::sqlite)?;
    Ok(CurrentControlsRetrySource {
        run_limits: run_limits(db, turn_id, &user_message_id, &chat_id)?,
        chat_id,
        user_message_id,
        text,
        attachment_ids,
        subsession_result: source_control(db, turn_id, "$.subsession_result")?,
        plan_mode: source_plan_mode(db, turn_id)?,
    })
}

/// The limits of a reply a command event or a schedule run started, never wider
/// than what the chat allows now. `None` when only the chat's current controls
/// apply.
fn run_limits(
    db: &Connection,
    turn_id: &str,
    message_id: &str,
    chat_id: &str,
) -> Result<Option<(AccessMode, Option<ScheduleRunContext>)>, AppStorageError> {
    let limits = match command_event::retry_context(db, message_id)? {
        Some(limits) => Some(limits),
        None => source_run(db, turn_id)?,
    };
    let Some((access, run)) = limits else {
        return Ok(None);
    };
    let chat = super::settings::conversation_access_mode(db, chat_id)?;
    Ok(Some((access.narrower(chat), run)))
}

/// The schedule run a source turn belongs to and what the schedule allows now.
/// The person who retries is there to answer approvals.
fn source_run(
    db: &Connection,
    turn_id: &str,
) -> Result<Option<(AccessMode, Option<ScheduleRunContext>)>, AppStorageError> {
    let stored: Option<ScheduleRunContext> = source_control(db, turn_id, "$.schedule_run")?;
    let Some(mut run) = stored else {
        return Ok(None);
    };
    let access = match schedule_now(db, &run.automation_id)? {
        Some((access, browser)) => {
            run.browser = Some(browser);
            access
        }
        // A result can inherit only the outside-content mark of a run without a
        // schedule: the chat alone limits its access.
        None if run.automation_id.is_empty() => AccessMode::FullAccess,
        // A connector's own reply has that mark on its message.
        None if run.connector_event => return Ok(None),
        None => {
            run.browser = Some(ScheduleBrowserOptions::default());
            AccessMode::ReadOnly
        }
    };
    run.unattended = false;
    // Only the turn the scheduler started can be late.
    run.scheduled_at = None;
    Ok(Some((access, Some(run))))
}

fn source_control<T: DeserializeOwned>(
    db: &Connection,
    turn_id: &str,
    path: &str,
) -> Result<Option<T>, AppStorageError> {
    let marker: Option<String> = db
        .query_row(
            "SELECT CASE WHEN json_valid(execution_controls_json) \
             THEN json_extract(execution_controls_json,?2) END \
             FROM turns WHERE id=?1",
            [turn_id, path],
            |row| row.get(0),
        )
        .map_err(AppStorageError::sqlite)?;
    marker
        .map(|json| serde_json::from_str(&json))
        .transpose()
        .map_err(|source| execution_controls_error().with_source(source))
}

fn source_plan_mode(db: &Connection, turn_id: &str) -> Result<Option<bool>, AppStorageError> {
    db.query_row(
        "SELECT CASE WHEN json_valid(execution_controls_json) \
         THEN json_extract(execution_controls_json,'$.plan_mode') END \
         FROM turns WHERE id=?1",
        [turn_id],
        |row| row.get(0),
    )
    .map_err(AppStorageError::sqlite)
}

/// Failed turns carry runtime retry eligibility on the row. Runtime faults
/// retain their existing validated fault-event requirement.
fn ensure_retryable(
    db: &Connection,
    turn_id: &str,
    state: &str,
    retryable: i64,
    _safe_error_code: Option<&str>,
) -> Result<(), AppStorageError> {
    let allowed = retryable == 1
        && match state {
            "runtime_fault" => runtime_fault_retryable(db, turn_id)?,
            "failed" => true,
            _ => false,
        };
    if allowed {
        Ok(())
    } else {
        Err(not_retryable_error())
    }
}

/// A durable resume is reserved for runtime faults and crash interruptions.
fn ensure_resume_retryable(
    db: &Connection,
    turn_id: &str,
    state: &str,
    retryable: i64,
    code: Option<&str>,
) -> Result<(), AppStorageError> {
    ensure_retryable(db, turn_id, state, retryable, code)?;
    if state == "failed" && code != Some(super::INTERRUPTED_TURN_CODE) {
        return Err(not_retryable_error());
    }
    Ok(())
}

/// `/retry-current` starts a fresh turn. A crash-interrupted turn may have run
/// tool effects that a fresh turn would run again, so only its resume
/// (`/retry`, which replays the recorded results) is offered.
fn ensure_fresh_retry_allowed(safe_error_code: Option<&str>) -> Result<(), AppStorageError> {
    if safe_error_code == Some(super::INTERRUPTED_TURN_CODE) {
        Err(not_retryable_error())
    } else {
        Ok(())
    }
}

/// `turn_id<>''` makes the partial `events_turn_id_idx` applicable.
pub(in crate::gateway::application) const RUNTIME_FAULT_SQL: &str = "SELECT payload_json \
    FROM events WHERE type='agent.turn_event' AND turn_id=?1 AND turn_id<>'' \
    AND json_extract(payload_json,'$.event.kind')='runtime.fault' ORDER BY id DESC LIMIT 1";

fn runtime_fault_retryable(db: &Connection, turn_id: &str) -> Result<bool, AppStorageError> {
    let payload_json = db
        .query_row(RUNTIME_FAULT_SQL, [turn_id], |row| row.get::<_, String>(0))
        .optional()
        .map_err(AppStorageError::sqlite)?;
    let Some(payload_json) = payload_json else {
        return Ok(false);
    };
    let Ok(value) = serde_json::from_str::<Value>(&payload_json) else {
        return Ok(false);
    };
    let Some(fault) = value
        .get("event")
        .and_then(|event| event.get("payload"))
        .and_then(Value::as_object)
    else {
        return Ok(false);
    };
    let has_safe_identity = ["faultId", "kind", "publicSummary"].iter().all(|key| {
        fault
            .get(*key)
            .and_then(Value::as_str)
            .map(|value| sanitize_public_text(value, ""))
            .is_some_and(|value| !value.is_empty())
    });
    Ok(has_safe_identity && fault.get("retryable").and_then(Value::as_bool) == Some(true))
}

/// A concurrent caller may already have reserved this source's durable retry identity.
fn ensure_current_retryable(
    db: &Connection,
    turn_id: &str,
    state: &str,
    retryable_flag: i64,
    code: Option<&str>,
) -> Result<(), AppStorageError> {
    let linked: bool = db
        .query_row(
            "SELECT fresh_retry_queue_id IS NOT NULL FROM turns WHERE id=?1",
            [turn_id],
            |r| r.get(0),
        )
        .map_err(AppStorageError::sqlite)?;
    if !linked {
        ensure_retryable(db, turn_id, state, retryable_flag, code)?;
    }
    ensure_fresh_retry_allowed(code)?;
    Ok(())
}
