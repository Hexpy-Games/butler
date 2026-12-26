//! Public session controls and plan proposal routes over the App owner.

use std::sync::Arc;

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, Uri},
    response::Response,
};
use serde_json::Value;

use super::{HttpError, HttpState, MAX_REQUEST_BODY_SIZE, json, read_body_with_limit};
use crate::gateway::{
    AppSessionControlUpdate, TurnModel,
    protocol::{APP_PROTOCOL_VERSION, ApiEnvelope},
};

pub(super) async fn route(
    state: Arc<HttpState>,
    request: Request<Body>,
    uri: &Uri,
) -> Result<Option<Response>, HttpError> {
    let Some(path) = uri.path().strip_prefix("/sessions/") else {
        return Ok(None);
    };
    if let Some(encoded) = path.strip_suffix("/controls")
        && !encoded.is_empty()
        && !encoded.contains('/')
    {
        let session_id = super::subsessions::decode_component(encoded)?;
        let method = request.method().clone();
        let data = match method {
            Method::GET => {
                state
                    .application
                    .get_session_controls_view(session_id)
                    .await?
            }
            Method::PATCH => {
                let body = parse_body(request).await?;
                state
                    .application
                    .update_session_controls_view(session_id, controls_update(&body)?)
                    .await?
            }
            _ => return Ok(None),
        };
        return json(
            StatusCode::OK,
            ApiEnvelope {
                protocol_version: APP_PROTOCOL_VERSION,
                data,
            },
        )
        .map(Some);
    }
    let Some((encoded_session, encoded_message)) = path
        .strip_suffix("/accept")
        .and_then(|path| path.split_once("/plan-proposals/"))
    else {
        return Ok(None);
    };
    if request.method() != Method::POST
        || encoded_session.is_empty()
        || encoded_session.contains('/')
        || encoded_message.is_empty()
        || encoded_message.contains('/')
    {
        return Ok(None);
    }
    let session_id = super::subsessions::decode_component(encoded_session)?;
    let message_id = super::subsessions::decode_component(encoded_message)?;
    let data = state
        .application
        .accept_plan_proposal(session_id, message_id, turn_model(request).await?)
        .await?;
    json(
        StatusCode::OK,
        ApiEnvelope {
            protocol_version: APP_PROTOCOL_VERSION,
            data,
        },
    )
    .map(Some)
}

/// The model named in the optional body of a request that starts a turn.
pub(super) async fn turn_model(request: Request<Body>) -> Result<TurnModel, HttpError> {
    let bytes = read_body_with_limit(request.into_body(), MAX_REQUEST_BODY_SIZE).await?;
    if bytes.is_empty() {
        return Ok(TurnModel::default());
    }
    serde_json::from_slice(&bytes).map_err(|_| HttpError::invalid_json())
}

fn controls_update(value: &Value) -> Result<AppSessionControlUpdate, HttpError> {
    let invalid = || {
        HttpError::public(
            400,
            "invalid_session_controls",
            "Session controls update contains unsupported fields.",
        )
    };
    let object = value.as_object().ok_or_else(invalid)?;
    if object.keys().any(|key| {
        !matches!(
            key.as_str(),
            "model" | "reasoning_effort" | "access_mode" | "plan_mode"
        )
    }) || object.get("model").is_some_and(|v| !v.is_string())
        || object.get("reasoning_effort").is_some_and(|v| {
            !matches!(
                v.as_str(),
                Some("default" | "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max")
            )
        })
        || object.get("access_mode").is_some_and(|v| {
            v.as_str()
                .is_none_or(|v| butler_turn::btcc::AccessMode::parse(v).is_none())
        })
        || object.get("plan_mode").is_some_and(|v| !v.is_boolean())
    {
        return Err(invalid());
    }
    Ok(AppSessionControlUpdate {
        model: object
            .get("model")
            .and_then(Value::as_str)
            .map(str::to_owned),
        reasoning_effort: object
            .get("reasoning_effort")
            .and_then(Value::as_str)
            .map(str::to_owned),
        access_mode: object
            .get("access_mode")
            .and_then(Value::as_str)
            .map(str::to_owned),
        plan_mode: object.get("plan_mode").and_then(Value::as_bool),
    })
}

async fn parse_body(request: Request<Body>) -> Result<Value, HttpError> {
    let bytes = read_body_with_limit(request.into_body(), MAX_REQUEST_BODY_SIZE).await?;
    serde_json::from_slice(&bytes).map_err(|_| HttpError::invalid_json())
}
