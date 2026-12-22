//! Authenticated BTCC Steward result admission through the canonical App queue.

use crate::gateway::InputOrigin;
use std::sync::Arc;

use axum::{
    body::Body,
    http::{Request, StatusCode},
    response::Response,
};
use serde_json::Value;

use super::{HttpError, HttpState, MAX_REQUEST_BODY_SIZE, json, read_body_with_limit};
use crate::gateway::{
    SendMessageCommand,
    protocol::{APP_PROTOCOL_VERSION, ApiEnvelope},
};

pub(super) async fn post(
    state: Arc<HttpState>,
    request: Request<Body>,
) -> Result<Response, HttpError> {
    let bytes = read_body_with_limit(request.into_body(), MAX_REQUEST_BODY_SIZE).await?;
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| HttpError::invalid_json())?;
    let object = value.as_object().ok_or_else(invalid_request)?;
    let required = |key: &str| {
        object
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .ok_or_else(invalid_request)
    };
    let relation_id = required("relation_id")?;
    let result_id = required("result_id")?;
    let safe_title = required("safe_title")?;
    let parent = required("parent_session_id")?;
    let chat_id = state.application.owner_chat(parent.clone()).await?;
    let text = required("text")?;
    let model = required("model_ref")?;
    let reasoning = required("reasoning_effort")?;
    let access = required("access_mode")?;
    if butler_turn::btcc::AccessMode::parse(&access).is_none() {
        return Err(invalid_request());
    }
    // Results from unattended schedule runs cannot wait for the user either (D8).
    let schedule_run = object
        .get("schedule_run")
        .cloned()
        .map(serde_json::from_value::<butler_turn::btcc::ScheduleRunContext>)
        .transpose()
        .map_err(|_| invalid_request())?
        .filter(|run| run.unattended || run.connector_event);
    let client = format!(
        "subsession-result:{}",
        butler_turn::btcc::digest_identity(&format!("{relation_id}\0{result_id}"))
    );
    let result = send(
        &state,
        SendMessageCommand {
            origin: InputOrigin::System,
            chat_id,
            request: crate::gateway::MessageSendRequest {
                image_edit: None,
                expected_project_id: None,
                content_parts: None,
                chat_id: None,
                text: Some(text.into()),
                client_message_id: Some(client.into()),
                attachments: None,
                model: Some(model.into()),
                reasoning_effort: Some(reasoning.into()),
                access_mode: Some(access.into()),
                plan_mode: None,
                subsession_result: Some(butler_turn::btcc::SubsessionResultContext {
                    parent_session_id: Some(parent),
                    child_session_id: object
                        .get("child_session_id")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    relation_id,
                    result_id,
                    safe_title,
                }),
                schedule_run,
            },
        },
    )
    .await?;
    json(
        StatusCode::ACCEPTED,
        ApiEnvelope {
            protocol_version: APP_PROTOCOL_VERSION,
            data: result,
        },
    )
}

/// An archived chat never starts a turn: its result is acknowledged as handled
/// without being sent, and the caller marks it delivered.
async fn send(state: &HttpState, command: SendMessageCommand) -> Result<Value, HttpError> {
    if state
        .application
        .session_archived(command.chat_id.clone())
        .await?
    {
        return Ok(serde_json::json!({"state": "archived"}));
    }
    Ok(state.application.send_subsession_result(command).await?)
}

fn invalid_request() -> HttpError {
    HttpError::public(400, "invalid_request", "Invalid internal subtask result.")
}
