//! Reviewed rename, archive, stop, move and delete of App conversations.

use std::{collections::HashSet, sync::Arc, time::Duration};

use http::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use butler_core::json::JsonDocument;
use butler_turn::btcc::{
    AdapterOutcome, BtccError, EffectAdapter, EffectAdapterError, EffectFailure, EffectFuture,
    ModelRoundToolCall, PlanBinding,
};

use crate::host::app::self_api::{SelfApi, SelfApiError};
use crate::host::{ActiveAppEndpoint, GuidedTools};

const CAPABILITY: &str = "manage_conversation_sessions";
const ROUTE: &str = "/internal/session-actions";
const ACTIONS: [&str; 6] = ["rename", "archive", "unarchive", "stop", "move", "delete"];
const MAX_SESSIONS: usize = 20;
const RESOLVE_DEADLINE: Duration = Duration::from_secs(60);
const APPLY_DEADLINE: Duration = Duration::from_secs(120);

pub(super) fn supports(name: &str) -> bool {
    name == CAPABILITY
}

/// The call's validated arguments.
struct Request {
    action: String,
    session_ids: Vec<String>,
    title: Option<String>,
    project_id: Option<String>,
}

/// The exact operation the user reviews; titles are the App's.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reviewed {
    action: String,
    chats: Vec<Chat>,
    unknown: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project_name: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Chat {
    session_id: String,
    title: String,
    /// The title the tool replaced, so a delete shows what the user knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous_title: Option<String>,
}

#[derive(Deserialize)]
struct ResolvedChat {
    session_id: String,
    runtime_session_id: String,
    title: String,
    previous_title: Option<String>,
}

/// The App's answer to a `resolve` request.
#[derive(Deserialize)]
struct Resolved {
    chats: Vec<ResolvedChat>,
    unknown: Vec<String>,
    project_name: Option<String>,
}

pub(super) async fn prepare(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    occurrence: &str,
    unasked: bool,
) -> Result<(String, Value, Arc<dyn EffectAdapter>), BtccError> {
    let Some(current_session_id) = owner.binding.app_session_id.clone() else {
        return Err(BtccError::relayed(
            "conversation_required",
            "This Turn is not bound to an App conversation.",
        ));
    };
    let request = validate(&call.arguments).ok_or_else(invalid_arguments)?;
    let mut input = Value::Object(call.arguments.clone());
    if !super::automation::restore_reviewed_input(owner, occurrence, &mut input).await? {
        let (reviewed, roots) = resolve(&owner.app_endpoint, request).await?;
        if unasked
            && matches!(reviewed.action.as_str(), "stop" | "archive")
            && owner
                .subsessions
                .users_work_held_below(owner.binding.turn_id.clone(), roots)
                .await?
        {
            return Err(BtccError::relayed(
                "steward_holds_users_work",
                "This Steward works on the user's Work, so this turn cannot stop it. Nothing was changed.",
            ));
        }
        input = serde_json::to_value(reviewed).map_err(|_| invalid_arguments())?;
    }
    let target = target_of(&input);
    let adapter = ConversationEffect {
        endpoint: owner.app_endpoint.clone(),
        current_session_id,
        target: target.clone(),
        unasked,
    };
    Ok((target, input, Arc::new(adapter)))
}

fn invalid_arguments() -> BtccError {
    BtccError::relayed(
        "conversation_action_invalid",
        "Conversation action inputs are invalid.",
    )
}

fn not_found() -> BtccError {
    BtccError::relayed("conversation_not_found", "Conversation not found.")
}

fn validate(input: &Map<String, Value>) -> Option<Request> {
    let known = ["action", "session_ids", "title", "project_id"];
    if input.keys().any(|key| !known.contains(&key.as_str())) {
        return None;
    }
    let action = input.get("action")?.as_str()?;
    let listed = input.get("session_ids")?.as_array()?;
    if !ACTIONS.contains(&action) || listed.is_empty() || listed.len() > MAX_SESSIONS {
        return None;
    }
    let mut seen = HashSet::new();
    let mut session_ids = Vec::new();
    for id in listed {
        let id = non_blank(id)?;
        if seen.insert(id.clone()) {
            session_ids.push(id);
        }
    }
    let optional = |key: &str| match input.get(key).filter(|value| !value.is_null()) {
        Some(value) => non_blank(value).map(Some),
        None => Some(None),
    };
    let title = optional("title")?;
    let project_id = optional("project_id")?;
    let renames = action == "rename";
    if renames != title.is_some()
        || renames && session_ids.len() != 1
        || action != "move" && project_id.is_some()
    {
        return None;
    }
    Some(Request {
        action: action.to_owned(),
        session_ids,
        title,
        project_id,
    })
}

fn non_blank(value: &Value) -> Option<String> {
    let text = value.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Ids the App knows become chats with the App's titles; the rest stay unknown.
async fn resolve(
    endpoint: &ActiveAppEndpoint,
    request: Request,
) -> Result<(Reviewed, Vec<String>), BtccError> {
    let body = json!({"op":"resolve","session_ids":request.session_ids,
        "project_id":request.project_id});
    let unavailable = || {
        BtccError::relayed(
            "app_gateway_unavailable",
            "The conversations could not be read.",
        )
    };
    let (status, payload) = post(endpoint, &body, RESOLVE_DEADLINE)
        .await
        .map_err(|_| unavailable())?;
    let payload = payload.ok_or_else(unavailable)?;
    if !status.is_success() {
        let error = &payload["error"];
        return Err(match (error["code"].as_str(), error["message"].as_str()) {
            (Some(code), Some(message)) => BtccError::relayed(code.to_owned(), message.to_owned()),
            _ => unavailable(),
        });
    }
    let resolved = Resolved::deserialize(&payload["data"]).map_err(|_| unavailable())?;
    let mut seen = HashSet::new();
    let (chats, roots): (Vec<_>, Vec<_>) = resolved
        .chats
        .into_iter()
        .filter(|chat| seen.insert(chat.session_id.clone()))
        .map(|chat| {
            (
                Chat {
                    session_id: chat.session_id,
                    title: chat.title,
                    previous_title: chat.previous_title,
                },
                chat.runtime_session_id,
            )
        })
        .unzip();
    if chats.is_empty() {
        return Err(not_found());
    }
    Ok((
        Reviewed {
            action: request.action,
            chats,
            unknown: resolved.unknown,
            title: request.title,
            project_id: request.project_id,
            project_name: resolved.project_name,
        },
        roots,
    ))
}

fn target_of(input: &Value) -> String {
    match input["action"].as_str().unwrap_or("") {
        "move" if input["project_id"].is_null() => "conversation:move_out".into(),
        action => format!("conversation:{action}"),
    }
}

async fn post(
    endpoint: &ActiveAppEndpoint,
    body: &Value,
    deadline: Duration,
) -> Result<(StatusCode, Option<Value>), SelfApiError> {
    let response = SelfApi::new(endpoint)
        .request(
            Method::POST,
            ROUTE,
            Some(body),
            None,
            Some(Instant::now() + deadline),
        )
        .await?;
    let status = response.status();
    let payload = response
        .bytes()
        .await
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    Ok((status, payload))
}

struct ConversationEffect {
    endpoint: Arc<ActiveAppEndpoint>,
    current_session_id: String,
    target: String,
    unasked: bool,
}

impl EffectAdapter for ConversationEffect {
    fn capability(&self) -> &str {
        CAPABILITY
    }

    fn binding(&self) -> PlanBinding {
        PlanBinding::AcceptedPlan
    }

    fn normalize_target(&self, target: &str) -> Result<String, EffectFailure> {
        (target == self.target)
            .then(|| self.target.clone())
            .ok_or_else(|| policy("conversation_target_mismatch"))
    }

    fn sanitize_target(&self, target: &str) -> Result<String, EffectFailure> {
        self.normalize_target(target)
    }

    fn normalize_input(&self, input: &Value) -> Result<Value, EffectFailure> {
        reviewed(input)
            .map(|_| input.clone())
            .ok_or_else(|| policy("conversation_input_invalid"))
    }

    fn dispatch<'a>(
        &'a self,
        target: &'a str,
        input: &'a Value,
        idempotency_key: &'a str,
        signal: &'a CancellationToken,
    ) -> EffectFuture<'a, AdapterOutcome> {
        Box::pin(async move {
            if target != self.target {
                return Ok(AdapterOutcome::NotApplied(adapter(
                    "conversation_target_mismatch",
                )));
            }
            self.apply(input, idempotency_key, signal, false).await
        })
    }

    fn reconcile<'a>(
        &'a self,
        target: &'a str,
        input: &'a Value,
        idempotency_key: &'a str,
        signal: &'a CancellationToken,
        attempts: i64,
        _: Option<&'a butler_turn::btcc::EffectError>,
    ) -> EffectFuture<'a, AdapterOutcome> {
        Box::pin(async move {
            if attempts <= 0 {
                return Ok(AdapterOutcome::NotApplied(adapter(
                    "conversation_not_dispatched",
                )));
            }
            if target != self.target {
                return Ok(AdapterOutcome::Uncertain(Some(adapter(
                    "conversation_target_mismatch",
                ))));
            }
            // The App applies a repeated request to the same end state.
            self.apply(input, idempotency_key, signal, true).await
        })
    }
}

/// Only the exact shape `resolve` builds.
fn reviewed(input: &Value) -> Option<Reviewed> {
    let reviewed = Reviewed::deserialize(input).ok()?;
    let action = reviewed.action.as_str();
    let valid = ACTIONS.contains(&action)
        && (1..=MAX_SESSIONS).contains(&reviewed.chats.len())
        && reviewed.title.is_some() == (action == "rename")
        && (action == "move" || reviewed.project_id.is_none())
        && reviewed.project_name.is_some() == reviewed.project_id.is_some();
    valid.then_some(reviewed)
}

fn policy(code: &str) -> EffectFailure {
    EffectFailure::policy(code.to_owned(), "Conversation effect identity is invalid.")
}

fn adapter(code: &str) -> EffectAdapterError {
    EffectAdapterError::new(code, "The conversation action outcome is unavailable.")
}

fn uncertain(code: &str) -> AdapterOutcome {
    AdapterOutcome::Uncertain(Some(adapter(code)))
}

impl ConversationEffect {
    async fn apply(
        &self,
        input: &Value,
        request_id: &str,
        signal: &CancellationToken,
        reconciling: bool,
    ) -> Result<AdapterOutcome, EffectFailure> {
        if signal.is_cancelled() {
            return Ok(AdapterOutcome::NotApplied(adapter(
                "conversation_cancelled",
            )));
        }
        let operation = reviewed(input).ok_or_else(|| policy("conversation_input_invalid"))?;
        let session_ids = operation
            .chats
            .iter()
            .map(|chat| chat.session_id.as_str())
            .collect::<Vec<_>>();
        let body = json!({"op":"apply","request_id":request_id,
            "current_session_id":self.current_session_id,"action":operation.action,
            "session_ids":session_ids,"title":operation.title,"project_id":operation.project_id,
            "unasked":self.unasked});
        let sent = tokio::select! {
            biased;
            () = signal.cancelled() => return Ok(uncertain("conversation_outcome_unknown")),
            sent = post(&self.endpoint, &body, APPLY_DEADLINE) => sent,
        };
        match sent {
            Ok((status, payload)) => apply_outcome(status, payload, &operation.unknown),
            Err(SelfApiError::Unavailable) if !reconciling => Ok(AdapterOutcome::NotApplied(
                adapter("app_gateway_unavailable"),
            )),
            Err(SelfApiError::Unavailable) => Ok(uncertain("app_gateway_unavailable")),
            Err(SelfApiError::Unknown) => Ok(uncertain("conversation_outcome_unknown")),
        }
    }
}

fn apply_outcome(
    status: StatusCode,
    payload: Option<Value>,
    unknown: &[String],
) -> Result<AdapterOutcome, EffectFailure> {
    let Some(mut payload) = payload else {
        return Ok(uncertain("conversation_response_invalid"));
    };
    if !status.is_success() {
        let code = payload["error"]["code"]
            .as_str()
            .unwrap_or("conversation_request_failed");
        return Ok(if status.is_client_error() {
            AdapterOutcome::NotApplied(adapter(code))
        } else {
            uncertain(code)
        });
    }
    let Value::Array(mut results) = payload["data"]["results"].take() else {
        return Ok(uncertain("conversation_response_invalid"));
    };
    results.extend(unknown.iter().map(|id| {
        json!({"session_id":id,"ok":false,
            "error":{"code":"conversation_not_found","message":"Conversation not found."}})
    }));
    JsonDocument::from_value(&json!({"results":results}))
        .map(AdapterOutcome::Applied)
        .map_err(|error| EffectFailure::adapter(error.to_string()).with_source(error))
}
