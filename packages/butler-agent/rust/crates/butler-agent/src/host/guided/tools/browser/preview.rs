//! Reviewed dev-server effects through the conversation authority lane.
use super::super::{GuidedTools, dispatch::encoded};
use super::{authority, client::Client};
use butler_core::json::JsonDocument;
use butler_turn::btcc::{
    AccessDecision, AccessMode, AdapterOutcome, CapabilityKind, EffectAccess, EffectAdapter,
    EffectAdapterError, EffectFailure, EffectFuture, EffectOutcome, ExecuteEffect,
    GuidedInvocation, ModelRoundToolCall, PlanBinding, ToolExecutionError,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

pub(super) async fn execute(
    owner: &GuidedTools,
    invocation: &GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
    occurrence: &str,
    client: Client,
) -> Result<JsonDocument, ToolExecutionError> {
    if owner.access_mode() == AccessMode::ReadOnly {
        return encoded(&json!({"status":"not_dispatched","reason":"read_only"}));
    }
    let input = match prepare_input(owner, call, occurrence).await {
        Ok(input) => input,
        Err(reason) => return encoded(&json!({"status":"not_dispatched","reason":reason})),
    };
    let target = if call.name == "preview_start" {
        if own_gateway(owner, &input) {
            return encoded(&json!({
                "status":"not_dispatched","reason":"preview_own_gateway",
                "recovery":"Open Butler's own URL with browser_open."
            }));
        }
        input["cwd"]
            .as_str()
            .map_or_else(|| format!("localhost:{}", input["port"]), str::to_owned)
    } else {
        input["preview_id"].as_str().unwrap_or("").to_owned()
    };
    let approval = match approval(owner, call, occurrence, (&input, &target)).await? {
        Ok(reference) => reference,
        Err(pending) => return encoded(&pending),
    };
    let work = owner
        .work
        .bound_work()
        .await
        .map_err(ToolExecutionError::Integrity)?
        .unwrap_or_else(|| super::super::effect::runtime_work::untracked(owner));
    let outcome = owner
        .effects
        .execute(ExecuteEffect {
            work,
            access: EffectAccess::Full,
            occurrence_id: Some(occurrence.into()),
            signal: invocation.cancellation.clone(),
            target,
            input: input.clone(),
            adapter: Arc::new(PreviewAdapter {
                client,
                input,
                name: call.name.clone(),
            }),
        })
        .await
        .map_err(|e| ToolExecutionError::Integrity(e.into()))?;
    let result = match outcome {
        EffectOutcome::Applied { result, .. } => {
            serde_json::from_str(result.as_str()).unwrap_or_else(|_| json!({"status":"unknown"}))
        }
        EffectOutcome::Uncertain { .. } => {
            json!({"status":"unknown","reason":"preview_result_unknown"})
        }
        _ => json!({"status":"not_dispatched","reason":"effect_refused"}),
    };
    super::settle(
        owner,
        approval,
        result["status"].as_str().unwrap_or("unknown"),
    )
    .await?;
    encoded(&result)
}

/// The approval a dev-server effect needs: none when the mode allows it and no
/// saved command ask governs its folder; otherwise the card's reference, or
/// `Err` with the pending or refused tool result.
async fn approval(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    occurrence: &str,
    (input, target): (&Value, &str),
) -> Result<Result<Option<String>, Value>, ToolExecutionError> {
    let decision = super::super::access::for_kind(
        owner,
        CapabilityKind::of_call(&call.name, &call.arguments, false),
    );
    let asked = super::super::access::preview_asked(owner, input)
        .await
        .map_err(ToolExecutionError::Integrity)?;
    if matches!(decision, AccessDecision::Allow) && !asked {
        return Ok(Ok(None));
    }
    let fresh = asked.then_some(super::super::access::FOLDER_ASK_REASON);
    Ok(
        match authority::gate_fresh(owner, call, occurrence, input, target, fresh).await? {
            authority::Gate::Pending(value) => Err(value),
            authority::Gate::Allowed(reference, _) => Ok(reference),
        },
    )
}

/// Butler's own gateway (its listener or its `/__o/` content port) is never a preview.
fn own_gateway(owner: &GuidedTools, input: &Value) -> bool {
    owner.app_endpoint.snapshot().is_some_and(|endpoint| {
        let port = input["port"].as_u64();
        port == Some(u64::from(endpoint.configured_port))
            || port == endpoint.content_port.map(u64::from)
    })
}
async fn prepare_input(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    occurrence: &str,
) -> Result<Value, &'static str> {
    let mut input = Value::Object(call.arguments.clone());
    if call.name == "preview_start" {
        if let Some(command) = input.get("command") {
            let workspace = owner.active_workspace_path();
            let path = input["cwd"].as_str().unwrap_or(".").to_owned();
            let cwd = tokio::task::spawn_blocking(move || {
                let root = butler_platform::secure_fs::canonicalize(&workspace)?;
                let cwd = butler_platform::secure_fs::canonicalize(root.join(path))?;
                if !cwd.is_dir() || !butler_platform::secure_fs::is_within(&cwd, &root) {
                    return Err(std::io::Error::other("outside_workspace"));
                }
                Ok(cwd.to_string_lossy().into_owned())
            })
            .await;
            let Ok(Ok(cwd)) = cwd else {
                return Err("invalid_cwd");
            };
            if command
                .as_str()
                .is_none_or(|s| s.trim().is_empty() || s.len() > 8192)
            {
                return Err("invalid_preview");
            }
            input["cwd"] = json!(cwd);
        } else {
            input
                .as_object_mut()
                .ok_or("invalid_preview")?
                .remove("cwd");
        }
        input["preview_id"] = json!(format!(
            "p-{:x}",
            Sha256::digest(format!("{}:{occurrence}", owner.binding.source_session_id))
        ));
        if input["port"]
            .as_u64()
            .is_none_or(|p| !(1024..=65535).contains(&p))
        {
            return Err("invalid_preview");
        }
    }
    input["agent"] = json!(owner.binding.source_session_id);
    input["always_confirm"] = json!(true);
    Ok(input)
}
struct PreviewAdapter {
    client: Client,
    input: Value,
    name: String,
}
impl EffectAdapter for PreviewAdapter {
    fn capability(&self) -> &'static str {
        if self.name == "preview_start" {
            "preview_start"
        } else {
            "preview_stop"
        }
    }
    fn binding(&self) -> PlanBinding {
        PlanBinding::AcceptedPlan
    }
    fn normalize_target(&self, target: &str) -> Result<String, EffectFailure> {
        Ok(target.into())
    }
    fn sanitize_target(&self, target: &str) -> Result<String, EffectFailure> {
        Ok(target.into())
    }
    fn normalize_input(&self, input: &Value) -> Result<Value, EffectFailure> {
        Ok(input.clone())
    }
    fn dispatch<'a>(
        &'a self,
        _: &'a str,
        _: &'a Value,
        _: &'a str,
        signal: &'a CancellationToken,
    ) -> EffectFuture<'a, AdapterOutcome> {
        Box::pin(async move {
            let result = self
                .client
                .call(
                    if self.name == "preview_start" {
                        "preview.start"
                    } else {
                        "preview.stop"
                    },
                    &Value::Null,
                    &self.input,
                    signal,
                )
                .await;
            JsonDocument::from_value(&result)
                .map(AdapterOutcome::Applied)
                .map_err(|e| EffectFailure::adapter(e.to_string()))
        })
    }
    fn reconcile<'a>(
        &'a self,
        _: &'a str,
        _: &'a Value,
        _: &'a str,
        _: &'a CancellationToken,
        attempts: i64,
        _: Option<&'a butler_turn::btcc::EffectError>,
    ) -> EffectFuture<'a, AdapterOutcome> {
        Box::pin(async move {
            Ok(if attempts == 0 {
                AdapterOutcome::NotApplied(EffectAdapterError::new(
                    "not_dispatched",
                    "No preview dispatched.",
                ))
            } else {
                AdapterOutcome::Uncertain(Some(EffectAdapterError::new(
                    "preview_result_unknown",
                    "Check the preview before starting another server.",
                )))
            })
        })
    }
}
