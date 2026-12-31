//! Butler-only tool boundary. Ask is a nonblocking canon draft, never authority wait.
use super::GuidedTools;
use butler_core::{json::JsonDocument, tool_protocol::ToolName};
use butler_turn::btcc::{AccessDecision, CapabilityKind, ModelRoundToolCall, ToolExecutionError};
use serde_json::{Value, json};

pub(super) async fn execute(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    call_id: &str,
) -> Result<JsonDocument, ToolExecutionError> {
    let queue = call.name == ToolName::CanonQueue;
    let writing = call.name == ToolName::CanonPropose;
    let decision = super::access::for_kind(
        owner,
        if writing {
            CapabilityKind::CanonProposal
        } else {
            CapabilityKind::InternalRead
        },
    );
    if matches!(decision, AccessDecision::Deny(_))
        || (queue && owner.access_mode() == butler_turn::btcc::AccessMode::ReadOnly)
    {
        return super::dispatch::encoded(
            &json!({"ok":false,"error":{"code":"read_only","message":"This conversation is read-only, so canon cannot change. Tell the user in one sentence; they can change the permission level."}}),
        );
    }
    let Some(session) = owner.binding.app_session_id.as_deref() else {
        return super::dispatch::encoded(&json!({"ok":false,"error":{"code":"no_app_chat"}}));
    };
    let mut result = request(
        owner,
        if queue {
            "queue"
        } else if writing {
            "propose"
        } else {
            "read"
        },
        json!({"session_id":session,
        "turn_id":owner.binding.turn_id,"call_id":call_id,"arguments":call.arguments,
        "apply":writing && decision==AccessDecision::Allow}),
    )
    .await;
    // A queue change answers with the run as it now is; say plainly that it is done.
    if queue && result.is_object() && result.get("ok").is_none() {
        result["ok"] = json!(true);
        result["message"] = json!(QUEUE_SET);
    }
    if writing && result["ok"] == true {
        let entry=(result["state"]=="draft").then(||json!({"ask_id":result["ask_id"],"kind":"canon_proposal",
            "title":call.arguments.get("summary"),"created_at":chrono::Utc::now().to_rfc3339(),"resolved_at":null}));
        owner.binding.open_asks.lock().replace_canon(entry);
    }
    if !writing {
        let mut works = std::collections::BTreeSet::new();
        work_ids(&result, &mut works);
        let mut outside_field = None;
        for work in works {
            let (outside, read) = owner.work.holds_outside_text(work).await;
            if outside {
                outside_field = Some("outside_content");
                break;
            }
            if read {
                outside_field = Some("read_outside");
            }
        }
        if let Some(field) = outside_field {
            result[field] = json!(true);
        }
    }
    super::dispatch::encoded(&result)
}
fn work_ids<'a>(value: &'a Value, works: &mut std::collections::BTreeSet<&'a str>) {
    if let Some(items) = value.as_array() {
        for item in items {
            work_ids(item, works);
        }
    } else if let Some(object) = value.as_object() {
        for (key, item) in object {
            if matches!(key.as_str(), "work_id" | "btcc_work_id")
                && let Some(id) = item.as_str()
            {
                works.insert(id);
            } else {
                work_ids(item, works);
            }
        }
    }
}

pub(super) async fn request(owner: &GuidedTools, action: &str, mut input: Value) -> Value {
    let Some(session) = owner.binding.app_session_id.as_deref() else {
        return json!({"ok":false,"error":{"code":"no_app_chat"}});
    };
    input["session_id"] = json!(session);
    let client = match crate::host::automation::client::ScheduleClient::active(&owner.app_endpoint)
    {
        Ok(client) => client,
        Err(error) => {
            return json!({"ok":false,"error":{"code":error.code(),"message":error.message()}});
        }
    };
    client
        .request(
            reqwest::Method::POST,
            &format!("/sessions/{session}/canon/{action}"),
            Some(input),
        )
        .await
        .unwrap_or_else(
            |error| json!({"ok":false,"error":{"code":error.code(),"message":error.message()}}),
        )
}

const QUEUE_SET: &str = "The run below is current. Its steps start on their own, each in its own Turn after this reply; call canon_queue again only for a change the user asks for.";
