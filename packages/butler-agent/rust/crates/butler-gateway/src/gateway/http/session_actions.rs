//! `/internal/session-actions`: the conversation tool resolves ids to App
//! chats, then applies one action to each of them.

use std::sync::Arc;

use axum::{
    body::Body,
    http::{Request, StatusCode},
    response::Response,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::project_session_mutations::close_committed_owner;
use super::{
    HttpError, HttpState, MAX_REQUEST_BODY_SIZE, json as response_json, read_body_with_limit,
};
use crate::gateway::protocol::{APP_PROTOCOL_VERSION, ApiEnvelope};
use crate::gateway::{AppSessionActionResult, AppSessionUpdate, GatewayApplicationError};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum ActionRequest {
    Resolve {
        session_ids: Vec<String>,
        project_id: Option<String>,
    },
    Apply(Apply),
}

#[derive(Deserialize)]
struct Apply {
    request_id: String,
    current_session_id: String,
    action: Action,
    session_ids: Vec<String>,
    title: Option<String>,
    project_id: Option<String>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Action {
    Rename,
    Archive,
    Unarchive,
    Stop,
    Move,
    Delete,
}

impl Action {
    fn name(self) -> &'static str {
        match self {
            Self::Rename => "rename",
            Self::Archive => "archive",
            Self::Unarchive => "unarchive",
            Self::Stop => "stop",
            Self::Move => "move",
            Self::Delete => "delete",
        }
    }
}

enum Outcome {
    /// With the title, when the action returns the conversation.
    Done(Option<String>),
    Deferred,
}

pub(super) async fn post(
    state: Arc<HttpState>,
    request: Request<Body>,
) -> Result<Response, HttpError> {
    let bytes = read_body_with_limit(request.into_body(), MAX_REQUEST_BODY_SIZE).await?;
    let input: ActionRequest = serde_json::from_slice(&bytes).map_err(|_| {
        HttpError::public(
            400,
            "conversation_action_invalid",
            "Conversation action inputs are invalid.",
        )
    })?;
    let data = match input {
        ActionRequest::Resolve {
            session_ids,
            project_id,
        } => {
            state
                .application
                .resolve_session_actions(session_ids, project_id)
                .await?
        }
        ActionRequest::Apply(request) => {
            let mut results = Vec::with_capacity(request.session_ids.len());
            for id in &request.session_ids {
                results.push(apply(&state, &request, id).await);
            }
            json!({"results":results})
        }
    };
    response_json(
        StatusCode::OK,
        ApiEnvelope {
            protocol_version: APP_PROTOCOL_VERSION,
            data,
        },
    )
}

/// One conversation's result; a failure does not stop the others.
async fn apply(state: &HttpState, request: &Apply, id: &str) -> Value {
    let before = match title_of(state, id).await {
        Ok(title) => title,
        Err(error) => return failed(id, "", error),
    };
    // A repeated delete finds the conversation already gone.
    if before.is_none() && matches!(request.action, Action::Delete) {
        return json!({"session_id":id,"title":"","ok":true});
    }
    let title = before.unwrap_or_default();
    match run(state, request, id).await {
        Ok(Outcome::Done(after)) => {
            json!({"session_id":id,"title":after.unwrap_or(title),"ok":true})
        }
        Ok(Outcome::Deferred) => {
            json!({"session_id":id,"title":title,"ok":true,"deferred":true})
        }
        Err(error) => failed(id, &title, error),
    }
}

async fn title_of(state: &HttpState, id: &str) -> Result<Option<String>, HttpError> {
    let resolved = state
        .application
        .resolve_session_actions(vec![id.to_owned()], None)
        .await?;
    Ok(resolved["chats"][0]["title"].as_str().map(str::to_owned))
}

async fn run(state: &HttpState, request: &Apply, id: &str) -> Result<Outcome, HttpError> {
    let application = &state.application;
    let id = id.to_owned();
    let deferred = application
        .defer_session_action(
            id.clone(),
            request.current_session_id.clone(),
            request.action.name().to_owned(),
        )
        .await?;
    if deferred {
        return Ok(Outcome::Deferred);
    }
    let title = match request.action {
        Action::Rename | Action::Unarchive => {
            let update = AppSessionUpdate {
                title: request.title.clone(),
                archived: matches!(request.action, Action::Unarchive).then_some(false),
                title_by_tool: true,
            };
            Some(application.update_session(id, update).await?.session.title)
        }
        Action::Archive => {
            let result = application.archive_session(id.clone(), None).await;
            close_changed(state, &id, result).await?
        }
        Action::Delete => {
            let result = application.delete_session(id.clone(), true).await;
            close_changed(state, &id, result).await?
        }
        Action::Stop => {
            application.stop_session(id).await?;
            None
        }
        Action::Move => {
            let operation = format!("{}:{id}", request.request_id);
            application
                .move_session(operation, id, request.project_id.clone())
                .await?;
            None
        }
    };
    Ok(Outcome::Done(title))
}

/// A change that committed is done, whatever failed after it.
async fn close_changed(
    state: &HttpState,
    id: &str,
    result: Result<AppSessionActionResult, GatewayApplicationError>,
) -> Result<Option<String>, HttpError> {
    let committed = result
        .as_ref()
        .err()
        .is_none_or(GatewayApplicationError::committed);
    match close_committed_owner(state, id, result).await {
        Ok(done) => Ok(Some(done.session.title)),
        Err(error) if committed => {
            let cause = &failed(id, "", error)["error"];
            tracing::warn!(session = %id, %cause, "A committed conversation change failed after it");
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn failed(id: &str, title: &str, error: HttpError) -> Value {
    let (code, message) = match error {
        HttpError::Public { code, message, .. } => (code, message),
        _ => (
            "internal_error".to_owned(),
            "The conversation could not be changed.".to_owned(),
        ),
    };
    json!({"session_id":id,"title":title,"ok":false,"error":{"code":code,"message":message}})
}
