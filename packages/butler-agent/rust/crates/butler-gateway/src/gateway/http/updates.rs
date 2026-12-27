use std::sync::Arc;

use axum::{
    body::Body,
    http::{Method, Request, StatusCode},
    response::Response,
};
use serde::Deserialize;

use crate::gateway::protocol::{APP_PROTOCOL_VERSION, ApiEnvelope};
use butler_runtime::operations::UpdateRequest;

use super::{HttpError, HttpState, json, read_body_with_limit};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProgressBody {
    stage: String,
}

const UPDATE_REQUEST_LIMIT: usize = 16 * 1024;

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct CheckBody {
    component: Option<String>,
    components: Option<Vec<String>>,
    /// Old clients send it.
    #[serde(rename = "channel")]
    _channel: Option<serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyBody {
    component: String,
    /// Old clients send it.
    #[serde(rename = "channel")]
    _channel: Option<serde::de::IgnoredAny>,
    dry_run: Option<bool>,
}

pub(super) async fn route(
    state: Arc<HttpState>,
    request: Request<Body>,
) -> Result<Response, HttpError> {
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let result = match (method, path.as_str()) {
        (Method::GET, "/updates") => state.application.app_update_status().await?,
        (Method::POST, "/updates/check") => {
            let body = read_body_with_limit(request.into_body(), UPDATE_REQUEST_LIMIT).await?;
            let input: CheckBody = if body.is_empty() || body.as_ref() == b"null" {
                CheckBody::default()
            } else {
                serde_json::from_slice(&body).map_err(|_| invalid_check())?
            };
            state
                .application
                .check_app_update(UpdateRequest {
                    component: input.component,
                    components: input.components,
                    ..UpdateRequest::default()
                })
                .await?
        }
        (Method::POST, "/updates/apply") => {
            let body = read_body_with_limit(request.into_body(), UPDATE_REQUEST_LIMIT).await?;
            let input: ApplyBody = serde_json::from_slice(&body).map_err(|_| invalid_apply())?;
            state
                .application
                .apply_app_update(UpdateRequest {
                    component: Some(input.component),
                    dry_run: input.dry_run.unwrap_or(false),
                    ..UpdateRequest::default()
                })
                .await?
        }
        (Method::POST, "/updates/cancel") => state.application.cancel_app_update().await?,
        (Method::POST, "/updates/progress") => {
            let body = read_body_with_limit(request.into_body(), UPDATE_REQUEST_LIMIT).await?;
            let input: ProgressBody = serde_json::from_slice(&body).map_err(|_| invalid_apply())?;
            state
                .application
                .report_app_update_progress(input.stage)
                .await?
        }
        _ => return Err(HttpError::public(404, "not_found", "Route not found.")),
    };
    json(
        StatusCode::OK,
        ApiEnvelope {
            protocol_version: APP_PROTOCOL_VERSION,
            data: result,
        },
    )
}

fn invalid_check() -> HttpError {
    HttpError::public(
        400,
        "invalid_update_check",
        "Update check request contains unsupported fields.",
    )
}
fn invalid_apply() -> HttpError {
    HttpError::public(
        400,
        "invalid_update_apply",
        "Update apply request requires a supported component.",
    )
}
