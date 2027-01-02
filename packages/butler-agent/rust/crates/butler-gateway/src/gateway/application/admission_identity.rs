//! Stable public message identity and exact immutable admission digest.

use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{AppIdentityClock, GatewayApplicationError, MessageContent, PreparedAppAdmission};
use crate::gateway::{InputOrigin, MessageSendRequest};
use butler_core::public_text::trim_js_whitespace;

pub(super) fn stable_client_id(
    value: Option<&Value>,
    clock: &dyn AppIdentityClock,
) -> Result<String, GatewayApplicationError> {
    let trimmed = value
        .and_then(Value::as_str)
        .map(trim_js_whitespace)
        .filter(|value| !value.is_empty());
    let Some(value) = trimmed else {
        return Ok(format!("client-{}", clock.new_uuid()));
    };
    Ok(canonical_client_id(value))
}

/// Canonical identity used by admission and durable custody lookups alike.
pub(crate) fn canonical_client_id(value: &str) -> String {
    if valid_client_uuid(value) {
        return value.to_ascii_lowercase();
    }
    let hash = format!("{:x}", Sha256::digest(value.as_bytes()));
    format!(
        "client-{}-{}-4{}-8{}-{}",
        &hash[..8],
        &hash[8..12],
        &hash[13..16],
        &hash[17..20],
        &hash[20..32]
    )
}

fn valid_client_uuid(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    lower.len() == 43
        && lower.starts_with("client-")
        && [15, 20, 25, 30]
            .into_iter()
            .all(|index| bytes[index] == b'-')
        && bytes[7..].iter().enumerate().all(|(index, byte)| {
            [8, 13, 18, 23].contains(&index)
                || byte.is_ascii_digit()
                || (b'a'..=b'f').contains(byte)
        })
}
pub(super) fn input_digest(
    request: &MessageSendRequest,
    prepared: &PreparedAppAdmission,
) -> Result<String, GatewayApplicationError> {
    let requested_ids = request
        .attachments
        .as_ref()
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|item| {
            item.get("file_id")
                .and_then(Value::as_str)
                .map_or("", trim_js_whitespace)
                .to_owned()
        })
        .collect::<Vec<_>>();
    let mut object = serde_json::Map::new();
    object.insert(
        "version".into(),
        Value::from(if requested_ids.is_empty() { 1 } else { 2 }),
    );
    object.insert("text".into(), prepared.text.clone().into());
    if let Some(content) = request.content_parts.as_ref() {
        object.insert(
            "content_parts".into(),
            serde_json::to_value(content).map_err(GatewayApplicationError::internal_from)?,
        );
    }
    if let Some(project) = request.expected_project_id.as_ref() {
        object.insert("expected_project_id".into(), project.clone().into());
    }
    // `plan_id` stays so digests of stored rows still match a replayed request.
    object.insert("explicit_controls".into(),json!({"model":request.model,"reasoning_effort":request.reasoning_effort,
        "access_mode":request.access_mode,"plan_mode":request.plan_mode,"plan_id":null,"authority_request_ref":null}));
    object.insert(
        "admission_identity".into(),
        prepared.admission_identity.clone(),
    );
    if !requested_ids.is_empty() {
        object.insert(
            "requested_attachment_ids".into(),
            serde_json::to_value(requested_ids).map_err(GatewayApplicationError::internal_from)?,
        );
    }
    let value = Value::Object(object);
    Ok(format!(
        "{:x}",
        Sha256::digest(stringify(&value)?.as_bytes())
    ))
}
pub(super) fn serialize_optional(
    value: Option<&MessageContent>,
) -> Result<Option<String>, GatewayApplicationError> {
    value.map(stringify).transpose()
}
pub(super) fn stringify(value: &impl serde::Serialize) -> Result<String, GatewayApplicationError> {
    serde_json::to_string(value).map_err(GatewayApplicationError::internal_from)
}

const STARTED_BY: &str = "SELECT CASE WHEN json_array_length(payload_json,'$.started_by')>0
                                 THEN payload_json -> '$.started_by' ELSE 'null' END
                     FROM app_initiated_messages WHERE id=?1 AND chat_id=?2
                     UNION ALL
                     SELECT COALESCE(source_json -> '$.startedBy','null')
                     FROM app_session_branches WHERE request_id=?3 AND target_session_id=?2
                     AND state='ready' AND json_type(source_json,'$.followUp')='text' LIMIT 1";

/// What a later answer's resolution records: its card, and the turn that asked.
fn note_answer(persisted: &mut Value, reference: &str, request: &MessageSendRequest) {
    persisted["message_origin"] = "question_followup".into();
    persisted["question_ref"] = reference.into();
    if let Some(started_by) = &request.started_by {
        persisted["started_by"] = serde_json::json!(started_by);
    }
}

/// Generated question replies are still queued messages, but cannot authorize chat settlements.
pub(super) fn resolve_message(
    db: &rusqlite::Connection,
    subscribers: &super::EventSubscribers,
    chat: &str,
    (request, origin): (&MessageSendRequest, InputOrigin),
    facts: &std::sync::Arc<super::AppSettingsFacts>,
    now: &str,
) -> Result<super::settings::ResolvedControls, super::storage::AppStorageError> {
    let answered = request
        .client_message_id
        .as_ref()
        .and_then(Value::as_str)
        .and_then(|id| id.strip_prefix(super::question_followup::CLIENT_ID_PREFIX));
    // A late answer is the person's own input, also when the restart path sends it.
    let origin = answered.map_or(origin, |_| InputOrigin::User);
    let mut resolution = super::settings::resolve_for_message_send(
        db,
        subscribers,
        chat,
        (request, origin),
        facts,
        now,
    )?;
    if let Some(reference) = answered {
        note_answer(&mut resolution.persisted, reference, request);
    }
    if let Some(id) = request.client_message_id.as_ref().and_then(Value::as_str) {
        if origin != InputOrigin::User {
            let started_by = db
                .query_row(
                    STARTED_BY,
                    rusqlite::params![id, chat, id.strip_prefix("branch-followup-")],
                    |row| row.get::<_, String>(0),
                )
                .optional()
                .map_err(super::storage::AppStorageError::sqlite)?;
            if let Some(started_by) = started_by {
                resolution.persisted["started_by"] =
                    serde_json::from_str(&started_by).map_err(|source| {
                        super::storage::AppStorageError::new(
                            super::storage::AppStorageCode::SettingsJsonFailed,
                            "Settings could not be encoded.",
                        )
                        .with_source(source)
                    })?;
            }
        }
        let connected: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM app_connector_deliveries WHERE id=?1)",
                [id],
                |r| r.get(0),
            )
            .map_err(super::storage::AppStorageError::sqlite)?;
        if connected {
            resolution.persisted["message_origin"] = "connector".into();
        }
        // A row without the mark was stored before the mark existed, so it counts as outside.
        let outside_step: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM app_initiated_messages WHERE id=?1 AND kind='pattern_run' AND json_extract(payload_json,'$.outside') IS NOT 0)",
                [id],
                |r| r.get(0),
            )
            .map_err(super::storage::AppStorageError::sqlite)?;
        if outside_step {
            resolution.persisted["message_origin"] = butler_turn::btcc::OUTSIDE_STEP_ORIGIN.into();
        }
        let text = request.text.as_ref().and_then(Value::as_str);
        let event = origin == InputOrigin::CommandEvent;
        let text = text.unwrap_or_default();
        if super::initiated::command_event::post(db, id, text, event, now)? {
            resolution.persisted["message_origin"] = "command_event".into();
        }
    }
    if let (Some(_), Some(started_by)) = (&request.schedule_run, &request.started_by) {
        resolution.persisted["started_by"] = json!((!started_by.is_empty()).then_some(started_by));
    }
    Ok(resolution)
}
