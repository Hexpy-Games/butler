//! Runtime-event sequencing, replay normalization, and terminal authority checks.

mod operation_chunk;

use rusqlite::{Connection, OptionalExtension};
use serde_json::{Map, Value};

use crate::gateway::application::storage::{AppStorageCode, AppStorageError};

pub(super) fn next_sequence(
    db: &Connection,
    field: &str,
    identity: &str,
) -> Result<u64, AppStorageError> {
    super::super::turn_event_sequence::next_sequence(db, field, identity)
}

pub(super) fn sequence(value: Option<&Value>, next: u64) -> u64 {
    value
        .and_then(Value::as_u64)
        .filter(|value| *value > 0 && *value >= next)
        .unwrap_or(next)
}

pub(super) fn prepare_runtime_payload(
    kind: &str,
    visibility: &str,
    payload: Option<&Map<String, Value>>,
) -> Result<Map<String, Value>, AppStorageError> {
    if !valid_kind(kind) {
        return Err(AppStorageError::new(
            AppStorageCode::AppTurnEventInvalid,
            "Unknown turn event kind",
        ));
    }
    if kind == "operation.output.chunk" {
        return operation_chunk::normalize(payload);
    }
    let mut payload = payload.cloned().unwrap_or_default();
    for key in ["sequence", "charCount", "callIndex", "argumentCharCount"] {
        let Some(value) = payload.get(key).and_then(Value::as_str) else {
            continue;
        };
        if !value.bytes().all(|byte| byte.is_ascii_digit()) {
            continue;
        }
        if let Ok(parsed) = value.parse::<u64>() {
            payload.insert(key.into(), parsed.into());
        }
    }
    validate_provider_stream(kind, visibility, &payload)?;
    if visibility == "internal" {
        return Ok(payload);
    }
    let operation = payload.get("bridgePhase").and_then(Value::as_str) == Some("btcc_operation");
    Ok(payload
        .into_iter()
        .filter(|(key, _)| key != "operatorSummary")
        .map(|(key, value)| {
            let sanitized = match value {
                // Streamed answer text is concatenated: keep its whitespace.
                Value::String(delta) if kind == "model.stream.text_delta" && key == "textDelta" => {
                    Value::String(butler_core::public_text::sanitize_public_delta(&delta))
                }
                Value::String(target)
                    if key == "inputLabel" && kind.starts_with("tool.") && operation =>
                {
                    Value::String(butler_core::public_text::sanitize_public_delta(&target))
                }
                value => sanitize_value(&value, &key, kind.starts_with("model.stream.")),
            };
            (key, sanitized)
        })
        .collect())
}

fn valid_kind(kind: &str) -> bool {
    matches!(
        kind,
        "turn.tool_batch.recorded"
            | "turn.started"
            | "turn.first_progress"
            | "turn.iteration.started"
            | "assistant.decision.delta"
            | "assistant.decision.completed"
            | "model.stream.text_delta"
            | "model.stream.reasoning_delta"
            | "model.stream.tool_call_delta"
            | "model.stream.completed"
            | "work.block.started"
            | "work.block.updated"
            | "work.block.completed"
            | "assistant.public_note"
            | "tool_call.finalized"
            | "tool.started"
            | "tool.progress"
            | "tool.completed"
            | "tool.failed"
            | "tool.cancelled"
            | "tool_result.finalized"
            | "tool_result.failed"
            | "operation.output.chunk"
            | "guard.started"
            | "guard.completed"
            | "cognition.feedback.captured"
            | "message.final.started"
            | "message.final.delta"
            | "message.final.completed"
            | "turn.observation"
            | "turn.continuation_scheduled"
            | "turn.continuation.requested"
            | "turn.continuation.limit_reached"
            | "turn.completed"
            | "turn.failed"
            | "turn.cancelled"
            | "turn.accepted"
            | "turn.acknowledged"
            | "turn.state_changed"
            | "assistant.decision"
            | "tool.invocation.started"
            | "tool.observation.recorded"
            | "completion.evidence.recorded"
            | "completion.reviewed"
            | "turn.outcome"
            | "runtime.fault"
            | "recovery.recorded"
            | "diagnostic.invariant_violation"
    )
}

fn validate_provider_stream(
    kind: &str,
    visibility: &str,
    payload: &Map<String, Value>,
) -> Result<(), AppStorageError> {
    let invalid = || {
        AppStorageError::new(
            AppStorageCode::AppTurnEventInvalid,
            "Invalid provider stream payload",
        )
    };
    let required_text = |key: &str| {
        payload
            .get(key)
            .and_then(Value::as_str)
            .map(|value| butler_core::public_text::sanitize_public_text(value, ""))
            .is_some_and(|value| !value.is_empty())
    };
    let integer = |key: &str| payload.get(key).and_then(Value::as_u64).is_some();
    // A text delta may be whitespace only (a line break between paragraphs).
    let delta = || {
        payload
            .get("textDelta")
            .and_then(Value::as_str)
            .is_some_and(|value| !value.is_empty())
    };
    match kind {
        "model.stream.text_delta"
            if !required_text("streamId")
                || !delta()
                || !matches!(
                    payload.get("target").and_then(Value::as_str),
                    Some("opening_decision" | "public_note" | "final_candidate")
                ) =>
        {
            Err(invalid())
        }
        "model.stream.reasoning_delta"
            if visibility != "internal" || !required_text("streamId") || !integer("charCount") =>
        {
            Err(invalid())
        }
        "model.stream.tool_call_delta"
            if !required_text("streamId")
                || !integer("callIndex")
                || !integer("sequence")
                || !integer("argumentCharCount")
                || (visibility == "public" && payload.contains_key("rawArgumentsDelta"))
                || !matches!(
                    payload.get("publicState").and_then(Value::as_str),
                    Some("generating" | "ready")
                ) =>
        {
            Err(invalid())
        }
        "model.stream.completed"
            if !required_text("streamId")
                || !matches!(
                    payload.get("status").and_then(Value::as_str),
                    Some("completed" | "failed" | "aborted" | "discarded")
                ) =>
        {
            Err(invalid())
        }
        _ => Ok(()),
    }
}

fn sanitize_value(value: &Value, key: &str, preserve_numbers: bool) -> Value {
    let fallback = if decision_key(key) {
        String::new()
    } else {
        fallback(key)
    };
    if matches!(key, "retryable" | "firstVisible" | "authorityCancellation") {
        return value.as_bool().map(Value::Bool).unwrap_or(Value::Null);
    }
    if key == "latencyMs"
        || key == "sourceRevision"
        || preserve_numbers
            && matches!(
                key,
                "sequence" | "charCount" | "callIndex" | "argumentCharCount"
            )
    {
        return non_negative_integer(Some(value))
            .map(Value::from)
            .unwrap_or(Value::Null);
    }
    match value {
        Value::String(text) => Value::String(butler_core::public_text::sanitize_public_text(
            text, &fallback,
        )),
        Value::Number(_) | Value::Bool(_) => Value::String(
            butler_core::public_text::sanitize_public_value(value, &fallback),
        ),
        Value::Array(values) => Value::Array(
            values
                .iter()
                .take(12)
                .enumerate()
                .map(|(index, value)| {
                    sanitize_value(value, &format!("{key}_{index}"), preserve_numbers)
                })
                .collect(),
        ),
        Value::Object(values) => Value::Object(
            values
                .iter()
                .map(|(child, value)| {
                    (
                        child.clone(),
                        sanitize_value(value, child, preserve_numbers),
                    )
                })
                .collect(),
        ),
        Value::Null => Value::Null,
    }
}

fn non_negative_integer(value: Option<&Value>) -> Option<u64> {
    match value? {
        Value::Number(number) => number.as_f64(),
        Value::String(text) if !text.trim().is_empty() => text.trim().parse().ok(),
        _ => None,
    }
    .filter(|value| value.is_finite() && *value >= 0.0)
    .map(|value| butler_core::json::saturating_u64(value.round()))
}

fn decision_key(key: &str) -> bool {
    matches!(
        key,
        "decision"
            | "decisionTitle"
            | "decisionSummary"
            | "decisionRationale"
            | "decisionNextStep"
            | "decisionEvidenceRefs"
            | "decisionSource"
            | "decisionId"
            | "summary"
            | "rationale"
            | "nextStep"
            | "evidenceRefs"
            | "modelCallId"
    )
}

fn fallback(key: &str) -> String {
    let mut output = String::new();
    for part in key.split(['_', '-']).filter(|part| !part.is_empty()) {
        if !output.is_empty() {
            output.push(' ');
        }
        let mut chars = part.chars();
        if let Some(first) = chars.next() {
            output.extend(first.to_uppercase());
            output.extend(chars);
        }
    }
    if output.is_empty() {
        "Value".into()
    } else {
        output
    }
}

pub(super) fn terminal_turn(db: &Connection, turn: &str) -> Result<bool, AppStorageError> {
    let state: String = db
        .query_row("SELECT state FROM turns WHERE id=?1", [turn], |row| {
            row.get(0)
        })
        .map_err(AppStorageError::sqlite)?;
    Ok(matches!(
        state.as_str(),
        "delivered" | "failed" | "cancelled" | "runtime_fault"
    ))
}

pub(super) fn wait_for_authority(
    db: &Connection,
    turn: &str,
    metadata: &Map<String, Value>,
) -> Result<bool, AppStorageError> {
    Ok(metadata.get("safeErrorCode").and_then(Value::as_str)
        == Some(crate::gateway::application::retry::INTERRUPTED_TURN_CODE)
        && metadata.get("replyCommitted").and_then(Value::as_bool) != Some(true)
        && terminal_authority_pending(db, turn)?)
}

pub(super) fn terminal_authority_pending(
    db: &Connection,
    turn: &str,
) -> Result<bool, AppStorageError> {
    // Crash recovery can report an interrupted run before the durable Stop
    // finishes. That report cannot replace the owner's pending cancellation.
    let stopping: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM turns t JOIN app_turn_cancel_outbox c ON c.turn_id=t.id \
         WHERE t.id=?1 AND t.state='cancelling' AND c.state IN ('pending','accepted'))",
            [turn],
            |row| row.get(0),
        )
        .map_err(AppStorageError::sqlite)?;
    if stopping {
        return Ok(true);
    }
    let exists = db
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='btcc_turns'",
            [],
            |_| Ok(()),
        )
        .optional()
        .map_err(AppStorageError::sqlite)?
        .is_some();
    if !exists {
        return Ok(false);
    }
    let state: Option<String> = db
        .query_row(
            "SELECT semantic_state FROM btcc_turns WHERE turn_id=?1",
            [turn],
            |row| row.get(0),
        )
        .optional()
        .map_err(AppStorageError::sqlite)?;
    Ok(state.is_some_and(|state| !matches!(state.as_str(), "delivered" | "cancelled")))
}

/// Persist admitted tool work once, even when no public tool progress is emitted.
pub(super) fn record_tool_work(
    db: &Connection,
    turn: &str,
    kind: &str,
) -> Result<(), AppStorageError> {
    if kind == "turn.tool_batch.recorded" {
        db.execute(
            "UPDATE turns SET tool_work_recorded=1 WHERE id=?1 AND tool_work_recorded=0",
            [turn],
        )
        .map_err(AppStorageError::sqlite)?;
    }
    Ok(())
}
