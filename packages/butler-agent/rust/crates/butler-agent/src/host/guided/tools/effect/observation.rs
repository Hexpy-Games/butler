//! Observation admission: preserve isolation where available, otherwise
//! ask-first approves the exact observation without requiring a Plan effect.
use super::super::access::ClassifiedAccess;
use super::super::dispatch::file_observation::{Gate, gate};
use super::{GuidedTools, ordinary};
use crate::host::guided::command::CommandScope;
use butler_core::{json::JsonDocument, tool_protocol::ToolName};
use butler_turn::btcc::{
    AccessDecision, AccessMode, AuthorityOutcomeInput, CapabilityKind, CommandSandbox, GrantUse,
    ModelRoundToolCall, ToolExecutionError,
};
use serde_json::Value;

pub(super) async fn execute(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    occurrence: &str,
    scope: &CommandScope<'_>,
) -> Result<Option<JsonDocument>, ToolExecutionError> {
    if call.name != ToolName::RunCommand
        || matches!(
            call.arguments.get("state_effect").and_then(Value::as_str),
            Some("mutation" | "remote_observation")
        )
    {
        return Ok(None);
    }
    let timing = crate::host::guided::command::timing::CommandTiming::new("admission");
    let mut input = Value::Object(call.arguments.clone());
    if input.get("state_effect").is_none() {
        input["state_effect"] = "read_only".into();
    }
    let access = super::super::access::decision(owner, call, &input)
        .await
        .map_err(ToolExecutionError::Integrity)?;
    if access.decision == AccessDecision::Deny(butler_turn::btcc::DenyReason::UserRule) {
        return super::denied_by_rule().map(Some);
    }
    if access.refused.is_some() {
        let message = super::super::access::FOLDER_NOT_GRANTABLE;
        return ordinary("folder_not_grantable", message, None).map(Some);
    }
    let needs_approval = matches!(access.decision, AccessDecision::Ask(_))
        || super::super::access::resumes(owner, occurrence);
    let widened = needs_approval && access.folder_ask != super::super::access::FolderAsk::OverAllow;
    let approval = if needs_approval {
        match approve(owner, call, occurrence, (&input, &access)).await? {
            Ok(reference) => reference,
            Err(pending) => return Ok(Some(pending)),
        }
    } else {
        None
    };
    timing.mark("authority_done");
    let mut approved_scope = scope.clone();
    approved_scope.allowed_folders = access.allowed_folders;
    // An approval widens the read roots; it never removes containment. Only
    // `sandbox: "none"`, command isolation off and an ungranted working
    // folder run uncontained.
    let uncontained = matches!(
        access.kind,
        CapabilityKind::CommandMutation {
            sandbox: CommandSandbox::Declined | CommandSandbox::Disabled
        }
    );
    if owner.access_mode() != AccessMode::FullAccess {
        if butler_platform::command_sandbox::approval_free_reads() && !uncontained {
            approved_scope.contained_reads = true;
            approved_scope.allowed_folders.extend(access.read_offer);
        } else {
            approved_scope.execution = crate::host::guided::command::CommandExecution::Registered;
        }
    }
    timing.mark("capabilities_done");
    let result = owner
        .command
        .run_observation(&call.arguments, approved_scope)
        .await
        .map(Some);
    if widened {
        // An approved observation may have read beyond the project (D5).
        owner.mark_external();
    }
    record_outcome(owner, approval, result.is_ok()).await?;
    match result {
        Ok(result) => Ok(result),
        Err(error) => ordinary(error.code(), error.message(), None).map(Some),
    }
}

/// Opens or resumes the card of an observation that needs approval: the
/// approved reference, or `Err` with the pending or refused tool result.
async fn approve(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    occurrence: &str,
    (input, access): (&Value, &ClassifiedAccess),
) -> Result<Result<Option<String>, JsonDocument>, ToolExecutionError> {
    let offer = access.folder_offer();
    // `Ask(Ignore)`: no saved permission may answer this card.
    let fresh = access.fresh_reason().or_else(|| {
        (access.decision == AccessDecision::Ask(GrantUse::Ignore))
            .then_some("authority.taintReason")
    });
    match gate(owner, call, occurrence, input, fresh, offer).await? {
        Gate::Pending(value) => JsonDocument::from_value(&value)
            .map(Err)
            .map_err(super::wire_error),
        Gate::Allowed(reference) => Ok(Ok(reference)),
    }
}

async fn record_outcome(
    owner: &GuidedTools,
    approval: Option<String>,
    applied: bool,
) -> Result<(), ToolExecutionError> {
    if let Some(request_ref) = approval {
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
    }
    Ok(())
}
