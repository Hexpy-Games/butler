use std::sync::Arc;

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, Uri},
    response::Response,
};
use serde::de::DeserializeOwned;

use super::{HttpError, HttpState, MAX_REQUEST_BODY_SIZE, read_body_with_limit};
use crate::gateway::{
    CreateAutomationRequest, InputOrigin, RunAutomationRequest, RunsQuery, UpdateAutomationRequest,
    protocol::{APP_PROTOCOL_VERSION, ApiEnvelope},
};

pub(super) async fn route(
    state: Arc<HttpState>,
    request: Request<Body>,
    uri: &Uri,
) -> Result<Response, HttpError> {
    let method = request.method().clone();
    let path = uri.path();
    #[cfg(feature = "e2e-fixtures")]
    if let Some(count) = scheduler_counter_route(&method, path) {
        return json(StatusCode::OK, count);
    }
    if method == Method::GET && path == "/automations" {
        let (target_session_id, include_deleted) = list_query(uri);
        return json(
            StatusCode::OK,
            state
                .application
                .list_automations(target_session_id, include_deleted)
                .await?,
        );
    }
    if method == Method::POST && path == "/automations" {
        let input: CreateAutomationRequest = body(request).await?;
        return json(
            StatusCode::CREATED,
            state.application.create_automation(input).await?,
        );
    }
    if method == Method::POST && path == "/automations/dispatch-due" {
        return json(
            StatusCode::ACCEPTED,
            state.application.dispatch_due_automations().await?,
        );
    }
    let suffix = path.strip_prefix("/automations/").ok_or_else(not_found)?;
    if method == Method::POST
        && let Some(id) = suffix.strip_suffix("/report-pause")
    {
        let input: ReportPauseRequest = body(request).await?;
        return json(
            StatusCode::OK,
            state
                .application
                .report_pause(decode(id)?, input.decision)
                .await?,
        );
    }
    // An unattended run reports a step it skipped for want of permission (D8).
    if method == Method::POST
        && let Some((id, run_id)) = suffix
            .strip_suffix("/attention")
            .and_then(|rest| rest.split_once("/runs/"))
    {
        let input: AttentionRequest = body(request).await?;
        return json(
            StatusCode::OK,
            state
                .application
                .automation_run_attention(
                    decode(id)?,
                    decode(run_id)?,
                    input.code,
                    input.tainted,
                    input.action,
                )
                .await?,
        );
    }
    if method == Method::POST
        && let Some(id) = suffix.strip_suffix("/run")
    {
        return run(state, request, id).await;
    }
    if let Some(response) = route_action(&state, &method, suffix, uri).await? {
        return Ok(response);
    }
    route_item(state, request, method, suffix).await
}

#[cfg(feature = "e2e-fixtures")]
fn scheduler_counter_route(method: &Method, path: &str) -> Option<usize> {
    if method != Method::GET || std::env::var_os("BUTLER_E2E_SCHEDULER_INSTRUMENTATION").is_none() {
        return None;
    }
    match path {
        "/automations/_test/scheduler-next-due-reads" => {
            Some(crate::gateway::application::next_due_read_count())
        }
        "/automations/_test/scheduler-dispatch-attempts" => {
            Some(crate::gateway::application::dispatch_attempt_count())
        }
        _ => None,
    }
}

async fn route_action(
    state: &Arc<HttpState>,
    method: &Method,
    suffix: &str,
    uri: &Uri,
) -> Result<Option<Response>, HttpError> {
    if method == Method::GET
        && let Some(id) = suffix.strip_suffix("/runs")
    {
        let mut query = super::params::query(uri);
        let limit = query
            .get("limit")
            .map(|value| value.parse::<usize>())
            .transpose()
            .map_err(|_| HttpError::public(400, "invalid_limit", "Invalid page size."))?;
        let cursor = query.remove("cursor");
        if cursor
            .as_ref()
            .is_some_and(|value| value.is_empty() || value.len() > 128)
        {
            return Err(HttpError::public(
                400,
                "invalid_cursor",
                "Invalid schedule runs page.",
            ));
        }
        let page = state
            .application
            .list_automation_runs(RunsQuery {
                id: decode(id)?,
                limit,
                cursor,
            })
            .await?;
        return Ok(Some(json(StatusCode::OK, page)?));
    }
    if method == Method::POST
        && let Some(id) = suffix.strip_suffix("/pause")
    {
        return Ok(Some(json(
            StatusCode::ACCEPTED,
            state
                .application
                .update_automation(
                    decode(id)?,
                    UpdateAutomationRequest {
                        state: Some("paused".into()),
                        ..Default::default()
                    },
                )
                .await?,
        )?));
    }
    if method == Method::POST
        && let Some(id) = suffix.strip_suffix("/resume")
    {
        return Ok(Some(json(
            StatusCode::ACCEPTED,
            state
                .application
                .update_automation(
                    decode(id)?,
                    UpdateAutomationRequest {
                        state: Some("enabled".into()),
                        ..Default::default()
                    },
                )
                .await?,
        )?));
    }
    Ok(None)
}

async fn run(
    state: Arc<HttpState>,
    request: Request<Body>,
    id: &str,
) -> Result<Response, HttpError> {
    let bytes = read_body_with_limit(request.into_body(), MAX_REQUEST_BODY_SIZE).await?;
    let user = serde_json::from_slice::<serde_json::Value>(&bytes)
        .is_ok_and(|body| body["origin"] == "user");
    let run = RunAutomationRequest {
        id: decode(id)?,
        origin: if user {
            InputOrigin::User
        } else {
            InputOrigin::System
        },
    };
    json(
        StatusCode::ACCEPTED,
        state.application.run_automation(run).await?,
    )
}

async fn route_item(
    state: Arc<HttpState>,
    request: Request<Body>,
    method: Method,
    suffix: &str,
) -> Result<Response, HttpError> {
    if suffix.contains('/') {
        return Err(not_found());
    }
    let id = decode(suffix)?;
    match method {
        Method::GET => json(StatusCode::OK, state.application.get_automation(id).await?),
        Method::PATCH => {
            let input: UpdateAutomationRequest = body(request).await?;
            json(
                StatusCode::OK,
                state.application.update_automation(id, input).await?,
            )
        }
        Method::DELETE => json(
            StatusCode::OK,
            state.application.delete_automation(id).await?,
        ),
        _ => Err(not_found()),
    }
}
async fn body<T: DeserializeOwned>(request: Request<Body>) -> Result<T, HttpError> {
    let bytes = read_body_with_limit(request.into_body(), MAX_REQUEST_BODY_SIZE).await?;
    serde_json::from_slice(&bytes).map_err(|_| HttpError::invalid_json())
}
fn decode(value: &str) -> Result<String, HttpError> {
    super::subsessions::decode_component(value)
}
fn query_value(uri: &Uri, key: &str) -> Option<String> {
    url::form_urlencoded::parse(uri.query()?.as_bytes())
        .find_map(|(name, value)| (name == key && !value.is_empty()).then(|| value.into_owned()))
}
fn list_query(uri: &Uri) -> (Option<String>, bool) {
    (
        query_value(uri, "target_session_id"),
        query_value(uri, "include_deleted").as_deref() == Some("true"),
    )
}
/// The body of a run attention report.
#[derive(serde::Deserialize)]
struct AttentionRequest {
    #[serde(default)]
    action: Option<serde_json::Value>,
    #[serde(default)]
    tainted: bool,
    code: String,
}
fn not_found() -> HttpError {
    HttpError::public(404, "not_found", "Route not found.")
}
fn json<T: serde::Serialize>(status: StatusCode, data: T) -> Result<Response, HttpError> {
    super::json(
        status,
        ApiEnvelope {
            protocol_version: APP_PROTOCOL_VERSION,
            data,
        },
    )
}

#[derive(serde::Deserialize)]
struct ReportPauseRequest {
    decision: String,
}
