//! Session-bound publication and bounded App self-check.
use std::time::Duration;

use http::Method;
use tokio::time::Instant;

use super::GuidedTools;
use crate::host::{ActiveAppEndpoint, app::self_api::SelfApi};
use butler_runtime::outputs::{OutputStore, PublishRequest};
use butler_turn::btcc::{GuidedInvocation, ModelRoundToolCall, ToolExecutionError};
use serde_json::{Value, json};

pub(super) async fn publish(
    owner: &GuidedTools,
    invocation: &GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
) -> Result<butler_core::json::JsonDocument, ToolExecutionError> {
    if matches!(
        super::access::for_kind(owner, butler_turn::btcc::CapabilityKind::ButlerOutput),
        butler_turn::btcc::AccessDecision::Deny(_)
    ) {
        return super::dispatch::encoded(&json!({"ok":false,"error":"tool_not_admitted"}));
    }
    let args = &call.arguments;
    let request = publish_request(owner, invocation, args);
    if owner
        .binding
        .allowed_tools_and_effects
        .as_ref()
        .is_some_and(|names| {
            !names.iter().any(|n| {
                n == "output_publish"
                    || n == "output_publish:workspace"
                    || n == "write_file:workspace"
            })
        })
    {
        return super::dispatch::encoded(&json!({"ok":false,"error":"tool_not_admitted"}));
    }
    let store = OutputStore::new(&owner.binding.butler_data);
    let inventory = owner
        .binding
        .workspace_reference
        .as_ref()
        .and_then(butler_turn::workspace::WorkspaceReference::read_inventory);
    let result = tokio::task::spawn_blocking(move || match inventory {
        Some(inventory) => store.publish_with_inventory(request, &inventory),
        None => store.publish(request),
    })
    .await;
    let value = match result {
        Ok(Ok((output, _))) if output.revisions.is_empty() => {
            json!({"published":false,"skipped_files":output.skipped_files})
        }
        Ok(Ok((output, new_blobs))) => {
            let revision = output.revisions.last().map_or(0, |r| r.revision);
            let check = check(owner, invocation, &json!({"output_id":output.output_id})).await;
            json!({"output_id":output.output_id,"revision":revision,"view":format!("/outputs/{}/view",output.output_id),"new_blobs":new_blobs,"skipped_files":output.skipped_files,"check":check})
        }
        Ok(Err(error)) => json!({"ok":false,"error":error.to_string()}),
        Err(_) => json!({"ok":false,"error":"output_publish_failed"}),
    };
    super::dispatch::encoded(&value)
}

/// The name this turn's outputs are stored under.
fn output_store(owner: &GuidedTools, invocation: &GuidedInvocation<'_>) -> String {
    invocation
        .turn
        .context
        .get("outputStore")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| owner.binding.app_session_id.clone())
        .unwrap_or_else(|| owner.binding.source_session_id.clone())
}

fn publish_request(
    owner: &GuidedTools,
    invocation: &GuidedInvocation<'_>,
    args: &serde_json::Map<String, Value>,
) -> PublishRequest {
    PublishRequest {
        workspace: owner.active_workspace_path(),
        path: args
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        entry: args.get("entry").and_then(Value::as_str).map(str::to_owned),
        title: args
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
        session_id: output_store(owner, invocation),
        message_id: invocation.turn.original_message_id.clone(),
        turn_id: owner.binding.turn_id.clone(),
    }
}

pub(super) async fn inspect(
    owner: &GuidedTools,
    invocation: &GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
) -> Result<butler_core::json::JsonDocument, ToolExecutionError> {
    let mut result = check(owner, invocation, &Value::Object(call.arguments.clone())).await;
    if result.get("image").is_some() {
        result["schema"] = json!("butler.output-check.v1");
    }
    super::dispatch::encoded(&result)
}
async fn check(owner: &GuidedTools, invocation: &GuidedInvocation<'_>, args: &Value) -> Value {
    let image = args["include_image"].as_bool().unwrap_or(false);
    {
        let mut state = owner.state.lock();
        if state.output_checks >= 6 || (image && state.output_images >= 3) {
            return json!({"status":"budget_exhausted"});
        }
        state.output_checks += 1;
        if image {
            state.output_images += 1;
        }
    }
    let Some(admin) = super::admin_client::AdminClient::new(owner).await else {
        return json!({"status":"unavailable","reason":"no_browser"});
    };
    if image
        && !vision(
            &admin.endpoint,
            &invocation.model_execution.active_model_ref(),
        )
        .await
    {
        return json!({"status":"unavailable","reason":"vision_required"});
    }
    let mut args = args.clone();
    args["session_id"] = json!(
        owner
            .binding
            .app_session_id
            .as_ref()
            .unwrap_or(&owner.binding.source_session_id)
    );
    let deadline = Instant::now() + Duration::from_secs(9);
    let request = admin.request(
        Method::POST,
        "/internal/browser/calls",
        Some(&args),
        Some(deadline),
    );
    let mut result = tokio::select! {
        () = invocation.cancellation.cancelled() => json!({"status":"unknown","reason":"cancelled"}),
        result = request => match result {
            Ok(response) if response.status().is_success() => response.bytes().await.ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_else(|| json!({"status":"unknown","reason":"invalid_result"})),
            _ => json!({"status":"unknown","reason":"browser_host_lost"}),
        }
    };
    // Output checks share the bounded retained browser context budget.
    let _ = super::browser::images::finish(owner, "output_check", &mut result).await;
    result
}
pub(super) async fn vision(endpoint: &ActiveAppEndpoint, model: &str) -> bool {
    let deadline = Instant::now() + Duration::from_secs(2);
    let Ok(response) = SelfApi::new(endpoint)
        .request(Method::GET, "/model-catalog", None, None, Some(deadline))
        .await
    else {
        return false;
    };
    let Ok(bytes) = response.bytes().await else {
        return false;
    };
    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
        return false;
    };
    value["data"]["models"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|m| {
            m["model_ref"] == model
                && m["image_input_support"] == "supported"
                && matches!(
                    m["image_carrier_protocol"].as_str(),
                    Some(
                        "openai_responses"
                            | "openai_chat_completions"
                            | "anthropic_messages"
                            | "gemini_generate_content"
                    )
                )
        })
}

/// Restores the per-turn output_check counters from the journal on resume.
pub(super) fn restore_output_checks(
    owner: &GuidedTools,
    records: &[butler_turn::btcc::ToolJournalSignature],
) {
    for record in records {
        let name = if record.tool_name == "tool_call" {
            record.arguments["id"]
                .as_str()
                .unwrap_or("")
                .strip_prefix("native:")
                .unwrap_or("")
        } else {
            &record.tool_name
        };
        if name == "output_check" || name == "output_publish" {
            let mut state = owner.state.lock();
            state.output_checks = state.output_checks.saturating_add(1);
            if record.arguments["include_image"] == true
                || record.arguments["arguments"]["include_image"] == true
            {
                state.output_images = state.output_images.saturating_add(1);
            }
        }
    }
}
