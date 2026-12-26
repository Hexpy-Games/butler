//! Turn actions: distinct source retries (existing Turn, current controls)
//! and cancel.

use std::sync::Arc;

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, Uri},
    response::Response,
};

use super::{HttpError, HttpState, json};
use crate::gateway::protocol::{APP_PROTOCOL_VERSION, ApiEnvelope};

pub(super) async fn route(
    state: Arc<HttpState>,
    request: Request<Body>,
    uri: &Uri,
) -> Result<Option<Response>, HttpError> {
    if request.method() != Method::POST {
        return Ok(None);
    }
    let Some(path) = uri.path().strip_prefix("/turns/") else {
        return Ok(None);
    };
    let (encoded_turn, current) = if let Some(id) = path.strip_suffix("/retry-current") {
        (id, true)
    } else if let Some(id) = path.strip_suffix("/retry") {
        (id, false)
    } else {
        return Ok(None);
    };
    if encoded_turn.is_empty() || encoded_turn.contains('/') {
        return Ok(None);
    }
    let turn_id = super::subsessions::decode_component(encoded_turn)?;
    let data = if current {
        serde_json::to_value(
            state
                .application
                .retry_turn_with_current_controls(
                    turn_id,
                    super::session_controls::turn_model(request).await?,
                )
                .await?,
        )
        .map_err(|_| HttpError::public(500, "internal_error", "Retry result is unavailable."))?
    } else {
        state.application.retry_turn(turn_id).await?
    };
    json(
        StatusCode::ACCEPTED,
        ApiEnvelope {
            protocol_version: APP_PROTOCOL_VERSION,
            data,
        },
    )
    .map(Some)
}

/// `POST /turns/{turn_id}/cancel`; `None` for any other request.
pub(super) async fn cancel(
    state: &Arc<HttpState>,
    method: &Method,
    uri: &Uri,
) -> Result<Option<Response>, HttpError> {
    let Some(encoded_turn) = uri
        .path()
        .strip_prefix("/turns/")
        .and_then(|value| value.strip_suffix("/cancel"))
        .filter(|value| *method == Method::POST && !value.is_empty() && !value.contains('/'))
    else {
        return Ok(None);
    };
    let data = state
        .application
        .cancel_turn(super::subsessions::decode_component(encoded_turn)?)
        .await?;
    json(
        StatusCode::ACCEPTED,
        ApiEnvelope {
            protocol_version: APP_PROTOCOL_VERSION,
            data,
        },
    )
    .map(Some)
}
