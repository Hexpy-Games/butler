//! File observations use the same durable decision and parent-conversation lane.
use super::super::effect::authority::turn_action;
use super::{GuidedTools, encoded, file_capability};
use butler_core::json::JsonDocument;
use butler_turn::btcc::{
    AccessDecision, AuthorityAdmissionInput, AuthorityAdmissionResult, AuthorityExecutionInput,
    AuthorityOutcomeInput, BtccError, FolderOffer, GrantUse, ModelRoundToolCall, RequestDecision,
    ToolExecutionError,
};
use serde_json::{Value, json};

pub(super) async fn execute(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    occurrence: &str,
) -> Result<JsonDocument, ToolExecutionError> {
    // Admit the paths execution opens: respelled to the place the OS reaches
    // before admission, as writes are, and never respelled again after it.
    let resolved = super::link_targets::resolve_paths(owner, call)
        .await
        .map_err(ToolExecutionError::Integrity)?;
    let args = normalized(owner, resolved.as_ref().unwrap_or(call))?;
    let mut access = super::super::access::decision(owner, call, &args)
        .await
        .map_err(ToolExecutionError::Integrity)?;
    let written = normalized(owner, call)?;
    if access.scope == butler_turn::btcc::TargetScope::Attachment && args != written {
        // Only the stored spelling the model wrote reads an attachment without
        // a card. A link to one is admitted as written, never as an attachment;
        // its card still names and binds the respelled path.
        access = super::super::access::decision(owner, call, &written)
            .await
            .map_err(ToolExecutionError::Integrity)?;
    }
    let gated = matches!(access.decision, butler_turn::btcc::AccessDecision::Ask(_))
        || super::super::access::resumes(owner, occurrence);
    let widened = gated && access.folder_ask != super::super::access::FolderAsk::OverAllow;
    let approval = if gated {
        match gate(
            owner,
            call,
            occurrence,
            &args,
            access.fresh_reason(),
            access.folder_offer(),
            access.decision,
        )
        .await?
        {
            Gate::Pending(result) => return encoded(&result),
            Gate::Allowed(reference) => reference,
        }
    } else {
        None
    };
    let result = file_capability(
        owner,
        call,
        &args,
        !widened
            && owner.access_mode().reviews_effects()
            && access.scope != butler_turn::btcc::TargetScope::Attachment,
        if widened {
            &[]
        } else {
            &access.allowed_folders
        },
    )
    .await;
    if widened {
        // An approved read reached beyond the project: external content (D5).
        owner.mark_widened(occurrence).await?;
    }
    let applied = result.as_ref().is_ok_and(|v| v["ok"] == true);
    record_read_outcome(owner, approval, applied).await?;
    encoded(&result.map_err(ToolExecutionError::Integrity)?)
}

/// Records how an approved read ended and consumes the approval.
async fn record_read_outcome(
    owner: &GuidedTools,
    approval: Option<String>,
    applied: bool,
) -> Result<(), ToolExecutionError> {
    let Some(request_ref) = approval else {
        return Ok(());
    };
    owner
        .authority
        .record_outcome(AuthorityOutcomeInput {
            request_ref,
            owner_session_id: owner.binding.owner_session_id.clone(),
            source_work_id: String::new(),
            status: if applied { "applied" } else { "failed" }.into(),
            receipt: None,
        })
        .await
        .map_err(|e| ToolExecutionError::Integrity(e.into()))?;
    *owner.authority_consumed.lock() = true;
    Ok(())
}

pub(in crate::host::guided::tools) enum Gate {
    Pending(Value),
    Allowed(Option<String>),
}

pub(in crate::host::guided::tools) async fn gate(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    occurrence: &str,
    args: &Value,
    fresh: Option<&'static str>,
    folder_offer: Option<FolderOffer>,
    decision: AccessDecision,
) -> Result<Gate, ToolExecutionError> {
    let resume = owner.binding.authority_request_ref.as_ref().filter(|_| {
        owner.binding.authority_source_call_id.as_deref() == Some(occurrence)
            && !*owner.authority_consumed.lock()
    });
    if let Some(reference) = resume {
        let stored = owner
            .authority
            .execution(AuthorityExecutionInput {
                owner_session_id: owner.binding.owner_session_id.clone(),
                request_ref: reference.clone(),
                source_session_id: Some(owner.binding.source_session_id.clone()),
                client_message_id: None,
                turn_id: owner.binding.turn_id.clone(),
            })
            .await
            .map_err(|e| ToolExecutionError::Integrity(e.into()))?;
        if stored.decision != RequestDecision::Allowed
            || !stored.source_work_id.is_empty()
            || !stored.plan_revision_id.is_empty()
            || stored.capability != call.name.as_str()
            || stored.normalized_input != *args
            || stored.source_call_id.as_deref() != Some(occurrence)
        {
            return Ok(Gate::Pending(
                json!({"ok":false,"error":"authority_request_identity_mismatch"}),
            ));
        }
        return Ok(Gate::Allowed(Some(reference.clone())));
    }
    let admitted = super::super::attention::admit(
        owner,
        admission_input(owner, call, occurrence, args, fresh, folder_offer, decision),
    )
    .await
    .map_err(|e| ToolExecutionError::Integrity(e.into()))?;
    Ok(match admitted {
        AuthorityAdmissionResult::Granted => Gate::Allowed(None),
        AuthorityAdmissionResult::Pending { request_ref, .. }
        | AuthorityAdmissionResult::Allowed { request_ref, .. } => Gate::Pending(json!({
            "ok":true,"authority_pending":true,"request_ref":request_ref,"status":"awaiting_allow"})),
        AuthorityAdmissionResult::Denied { .. } => {
            Gate::Pending(json!({"ok":false,"error":"authority_request_denied"}))
        }
        AuthorityAdmissionResult::Modified { .. } => {
            Gate::Pending(json!({"ok":false,"error":"authority_request_modified"}))
        }
        AuthorityAdmissionResult::Unattended { permission_applies } => {
            Gate::Pending(super::super::turn_guard::unattended_feedback(
                permission_applies,
                &call.name,
                &observed(call, args),
            ))
        }
    })
}

fn admission_input(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    occurrence: &str,
    args: &Value,
    fresh: Option<&'static str>,
    folder_offer: Option<FolderOffer>,
    decision: AccessDecision,
) -> AuthorityAdmissionInput {
    AuthorityAdmissionInput {
        owner_session_id: owner.binding.owner_session_id.clone(),
        source_session_id: owner.binding.source_session_id.clone(),
        source_turn_id: owner.binding.turn_id.clone(),
        operation_occurrence_id: Some(occurrence.into()),
        source_work_id: String::new(),
        workspace_path: owner.active_workspace_path().to_string_lossy().into_owned(),
        plan_revision_id: String::new(),
        action_key: occurrence.into(),
        authority_generation: 1,
        capability: call.name.clone(),
        target: request_target(call, args),
        normalized_input: args.clone(),
        folder_offer,
        model_ref: owner.binding.model_ref.clone(),
        reasoning_effort: owner.binding.reasoning_effort.clone(),
        category: Some(category(call).into()),
        public_action_title: Some(approval_reason(call, fresh)),
        honor_standing_permission: decision.honors_grants() && fresh.is_none(),
        turn_action: (decision == AccessDecision::Ask(GrantUse::ThisTurn))
            .then(|| turn_action(call)),
        unattended: owner.unattended(),
    }
}

fn category(call: &ModelRoundToolCall) -> &'static str {
    if matches!(call.name.as_str(), "web_read" | "web_search") {
        "reviewed_effect"
    } else if call.name == "run_command" {
        "command_observation"
    } else {
        "file_observation"
    }
}

/// What an observation reads, for an unattended run's report.
fn observed(call: &ModelRoundToolCall, args: &Value) -> String {
    if call.name == "web_search" {
        return super::web::search_text(args);
    }
    let paths: Vec<&str> = if call.name == "web_read" {
        args["url"].as_str().into_iter().collect()
    } else if call.name == "run_command" {
        args["command"]
            .as_str()
            .and_then(|command| command.split_whitespace().next())
            .into_iter()
            .collect()
    } else if call.name == "read_file" {
        args["requests"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|request| request["path"].as_str())
            .collect()
    } else {
        args["root"].as_str().into_iter().collect()
    };
    paths.join(", ")
}

pub(in crate::host::guided::tools) fn normalized(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
) -> Result<Value, ToolExecutionError> {
    let workspace = owner
        .binding
        .workspace_reference
        .as_ref()
        .map(butler_turn::workspace::WorkspaceReference::get)
        .transpose()
        .map_err(|e| {
            ToolExecutionError::Integrity(BtccError::relayed(e.code(), "Workspace unavailable"))
        })?
        .unwrap_or_else(|| owner.binding.workspace_path.clone());
    let absolute = |path: &str| -> String {
        butler_platform::tool_paths::resolve(&workspace, path)
            .map(|target| target.to_string_lossy().into_owned())
            .unwrap_or_else(|_| path.to_owned())
    };
    let mut args = Value::Object(call.arguments.clone());
    if call.name == "read_file" {
        if let Some(requests) = args["requests"].as_array_mut() {
            for request in requests {
                if let Some(path) = request["path"].as_str() {
                    request["path"] = json!(absolute(path));
                }
            }
        }
    } else {
        args["root"] = json!(absolute(args["root"].as_str().unwrap_or(".")));
    }
    Ok(args)
}

fn request_target(call: &ModelRoundToolCall, args: &Value) -> String {
    if matches!(call.name.as_str(), "web_read" | "web_search") {
        observed(call, args)
    } else {
        format!("observation:{}", call.name)
    }
}
fn approval_reason(call: &ModelRoundToolCall, fresh: Option<&'static str>) -> String {
    if let Some(reason) = fresh {
        reason.into()
    } else if matches!(call.name.as_str(), "web_read" | "web_search") {
        "authority.taintReason".into()
    } else {
        call.name.clone()
    }
}
