//! Project and session lifecycle HTTP adapters over the durable App owner.

use std::sync::Arc;

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, Uri},
    response::Response,
};
use serde_json::Value;

use super::{HttpError, HttpState, MAX_REQUEST_BODY_SIZE, json, query, read_body_with_limit};
use crate::gateway::{
    AppProjectUpdate, AppSessionUpdate, GatewayApplicationError,
    protocol::{APP_PROTOCOL_VERSION, ApiEnvelope},
};

pub(super) async fn route(
    state: Arc<HttpState>,
    request: Request<Body>,
    uri: &Uri,
) -> Result<Option<Response>, HttpError> {
    if uri.path() == "/sessions/general/clear" && request.method() == Method::POST {
        return clear_general(state, request).await.map(Some);
    }
    if uri.path() == "/sessions/repair" && request.method() == Method::POST {
        return json(
            StatusCode::OK,
            ApiEnvelope {
                protocol_version: APP_PROTOCOL_VERSION,
                data: state.application.repair_conversations().await?,
            },
        )
        .map(Some);
    }
    if uri.path().starts_with("/projects/") {
        return project_route(state, request, uri).await;
    }
    if uri.path().starts_with("/sessions/") {
        return session_route(state, request, uri).await;
    }
    Ok(None)
}

async fn clear_general(
    state: Arc<HttpState>,
    request: Request<Body>,
) -> Result<Response, HttpError> {
    let value = parse_body(request).await?;
    let title = value
        .get("title")
        .and_then(Value::as_str)
        .filter(|title| !title.trim().is_empty() && title.len() <= 256)
        .ok_or_else(|| {
            HttpError::public(400, "session_title_required", "Session title is required.")
        })?;
    json(
        StatusCode::OK,
        ApiEnvelope {
            protocol_version: APP_PROTOCOL_VERSION,
            data: state.application.clear_general(title.to_owned()).await?,
        },
    )
}

async fn project_route(
    state: Arc<HttpState>,
    request: Request<Body>,
    uri: &Uri,
) -> Result<Option<Response>, HttpError> {
    let method = request.method().clone();
    let path = uri.path();
    if method == Method::PATCH
        && let Some(encoded) = resource_id(path, "/projects/")
    {
        let value = parse_body(request).await?;
        let input = project_patch(&value)?;
        let id = super::subsessions::decode_component(encoded)?;
        return json(
            StatusCode::OK,
            ApiEnvelope {
                protocol_version: APP_PROTOCOL_VERSION,
                data: state.application.update_project(id, input).await?,
            },
        )
        .map(Some);
    }
    if method == Method::POST
        && let Some(encoded) = action_id(path, "/projects/", "/archive")
    {
        let id = super::subsessions::decode_component(encoded)?;
        let data =
            close_project_owners(&state, state.application.archive_project(id).await).await?;
        return json(
            StatusCode::OK,
            ApiEnvelope {
                protocol_version: APP_PROTOCOL_VERSION,
                data,
            },
        )
        .map(Some);
    }
    if method == Method::POST
        && let Some(encoded) = action_id(path, "/projects/", "/pin")
    {
        let value = parse_body(request).await?;
        let pinned = value
            .as_object()
            .and_then(|object| object.get("pinned"))
            .and_then(Value::as_bool);
        return json(
            StatusCode::OK,
            ApiEnvelope {
                protocol_version: APP_PROTOCOL_VERSION,
                data: state
                    .application
                    .pin_project(super::subsessions::decode_component(encoded)?, pinned)
                    .await?,
            },
        )
        .map(Some);
    }
    if method == Method::DELETE
        && let Some(encoded) = resource_id(path, "/projects/")
    {
        let permanent = query(uri)
            .get("permanent")
            .is_some_and(|value| value == "true");
        let result = state
            .application
            .delete_project(super::subsessions::decode_component(encoded)?, permanent)
            .await;
        let data = close_project_owners(&state, result).await?;
        return json(
            StatusCode::OK,
            ApiEnvelope {
                protocol_version: APP_PROTOCOL_VERSION,
                data,
            },
        )
        .map(Some);
    }
    Ok(None)
}

async fn session_route(
    state: Arc<HttpState>,
    request: Request<Body>,
    uri: &Uri,
) -> Result<Option<Response>, HttpError> {
    let method = request.method().clone();
    let path = uri.path();
    if let Some(response) = background_commands(&state, &method, path).await? {
        return Ok(Some(response));
    }
    if method == Method::PATCH
        && let Some(encoded) = resource_id(path, "/sessions/")
    {
        let value = parse_body(request).await?;
        let input = session_patch(&value).ok_or_else(|| {
            HttpError::public(
                400,
                "invalid_session_update",
                "Session update contains unsupported fields.",
            )
        })?;
        let id = super::subsessions::decode_component(encoded)?;
        let archive = input.archived == Some(true);
        let result = state.application.update_session(id.clone(), input).await;
        let data = if archive {
            close_committed_owner(&state, &id, result).await?
        } else {
            result?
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
    session_lifecycle(state, &method, uri).await
}

async fn session_lifecycle(
    state: Arc<HttpState>,
    method: &Method,
    uri: &Uri,
) -> Result<Option<Response>, HttpError> {
    let path = uri.path();
    if *method == Method::POST
        && let Some(encoded) = action_id(path, "/sessions/", "/archive")
    {
        let id = super::subsessions::decode_component(encoded)?;
        let result = state.application.archive_session(id.clone(), None).await;
        let data = close_committed_owner(&state, &id, result).await?;
        return json(
            StatusCode::OK,
            ApiEnvelope {
                protocol_version: APP_PROTOCOL_VERSION,
                data,
            },
        )
        .map(Some);
    }
    if *method == Method::POST
        && let Some(encoded) = action_id(path, "/sessions/", "/composing")
    {
        let id = super::subsessions::decode_component(encoded)?;
        return json(
            StatusCode::OK,
            ApiEnvelope {
                protocol_version: APP_PROTOCOL_VERSION,
                data: state.application.composing(id).await?,
            },
        )
        .map(Some);
    }
    if *method == Method::POST
        && let Some(encoded) = action_id(path, "/sessions/", "/read")
    {
        let id = super::subsessions::decode_component(encoded)?;
        return json(
            StatusCode::OK,
            ApiEnvelope {
                protocol_version: APP_PROTOCOL_VERSION,
                data: state.application.mark_session_read(id).await?,
            },
        )
        .map(Some);
    }
    if *method == Method::DELETE
        && let Some(encoded) = resource_id(path, "/sessions/")
    {
        let permanent = query(uri)
            .get("permanent")
            .is_some_and(|value| value == "true");
        let id = super::subsessions::decode_component(encoded)?;
        let result = state
            .application
            .delete_session(id.clone(), permanent)
            .await;
        let data = close_committed_owner(&state, &id, result).await?;
        return json(
            StatusCode::OK,
            ApiEnvelope {
                protocol_version: APP_PROTOCOL_VERSION,
                data,
            },
        )
        .map(Some);
    }
    Ok(None)
}

/// A session's background commands: the list, and stopping or viewing one.
async fn background_commands(
    state: &Arc<HttpState>,
    method: &Method,
    path: &str,
) -> Result<Option<Response>, HttpError> {
    let parts: Vec<_> = path.split('/').collect();
    let data = match (method, parts.as_slice()) {
        (&Method::GET, ["", "sessions", id, "background-commands"]) => {
            let id = super::subsessions::decode_component(id)?;
            return super::read_routes::get_background_commands(state, &id).map(Some);
        }
        (&Method::POST, ["", "sessions", id, "background-commands", job, "stop"]) => {
            let id = super::subsessions::decode_component(id)?;
            let job = super::subsessions::decode_component(job)?;
            state
                .background_commands
                .stop(&id, &job)
                .await
                .map_err(|reason| match reason {
                    "background_stop_failed" => {
                        HttpError::public(500, reason, "The command did not stop.")
                    }
                    _ => HttpError::public(404, reason, "Command not found."),
                })?;
            serde_json::json!({"status":"ok"})
        }
        (&Method::POST, ["", "sessions", id, "background-commands", job, "view"]) => {
            let id = super::subsessions::decode_component(id)?;
            let job = super::subsessions::decode_component(job)?;
            let status = state.background_commands.status(&id, &job);
            let refused = |reason| HttpError::public(404, reason, "Command not found.");
            let port = status.map_err(refused)?["port"]
                .as_u64()
                .and_then(|port| u16::try_from(port).ok())
                .ok_or_else(|| refused("no_port"))?;
            let mount = state
                .background_commands
                .mount(&id, port)
                .map_err(refused)?;
            serde_json::json!({"id":mount,"url":format!("/previews/{mount}/view")})
        }
        _ => return Ok(None),
    };
    json(
        StatusCode::OK,
        ApiEnvelope {
            protocol_version: APP_PROTOCOL_VERSION,
            data,
        },
    )
    .map(Some)
}

async fn close_project_owners(
    state: &HttpState,
    result: Result<crate::gateway::AppProjectActionResult, GatewayApplicationError>,
) -> Result<crate::gateway::AppProjectActionResult, HttpError> {
    let sessions = match &result {
        Ok(data) => data.deleted_sessions.as_slice(),
        Err(error) => error.committed_sessions(),
    };
    let mut closed = Ok(());
    for id in sessions {
        let outcome = super::browser_host::agent_calls::close_owner(state, id).await;
        if closed.is_ok() {
            closed = outcome;
        }
    }
    // Attempt every committed owner and preserve the application's error first.
    let data = result?;
    closed?;
    Ok(data)
}

pub(super) async fn close_committed_owner<T>(
    state: &HttpState,
    id: &str,
    result: Result<T, GatewayApplicationError>,
) -> Result<T, HttpError> {
    let closed = if result
        .as_ref()
        .err()
        .is_none_or(GatewayApplicationError::committed)
    {
        super::browser_host::agent_calls::close_owner(state, id).await
    } else {
        Ok(())
    };
    // Always close committed owners, preserving the application failure if both fail.
    let data = result?;
    closed?;
    Ok(data)
}

fn project_patch(value: &Value) -> Result<AppProjectUpdate, HttpError> {
    let Some(object) = value.as_object() else {
        return Ok(AppProjectUpdate::default());
    };
    if object
        .get("archived")
        .is_some_and(|value| !value.is_boolean())
    {
        return Err(HttpError::public(
            400,
            "invalid_request",
            "Project update contains unsupported fields.",
        ));
    }
    Ok(AppProjectUpdate {
        display_name: object
            .get("display_name")
            .and_then(Value::as_str)
            .map(str::to_owned),
        pinned: object.get("pinned").and_then(Value::as_bool),
        archived: object.get("archived").and_then(Value::as_bool),
    })
}

fn session_patch(value: &Value) -> Option<AppSessionUpdate> {
    let object = value.as_object()?;
    if object
        .keys()
        .any(|key| !matches!(key.as_str(), "title" | "archived"))
        || object.get("title").is_some_and(|value| !value.is_string())
        || object
            .get("archived")
            .is_some_and(|value| !value.is_boolean())
    {
        return None;
    }
    Some(AppSessionUpdate {
        title: object
            .get("title")
            .and_then(Value::as_str)
            .map(str::to_owned),
        archived: object.get("archived").and_then(Value::as_bool),
        title_by_tool: false,
    })
}

async fn parse_body(request: Request<Body>) -> Result<Value, HttpError> {
    let bytes = read_body_with_limit(request.into_body(), MAX_REQUEST_BODY_SIZE).await?;
    serde_json::from_slice(&bytes).map_err(|_| HttpError::invalid_json())
}

fn resource_id<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    path.strip_prefix(prefix)
        .filter(|value| !value.is_empty() && !value.contains('/'))
}

fn action_id<'a>(path: &'a str, prefix: &str, suffix: &str) -> Option<&'a str> {
    path.strip_prefix(prefix)
        .and_then(|value| value.strip_suffix(suffix))
        .filter(|value| !value.is_empty() && !value.contains('/'))
}
