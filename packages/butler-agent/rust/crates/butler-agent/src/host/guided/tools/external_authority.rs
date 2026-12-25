//! Access classification and authority admission for external runner built-in tool calls.

use butler_core::json::JsonDocument;
use butler_turn::btcc::{
    AccessDecision, AuthorityAdmissionInput, AuthorityAdmissionResult, BtccError, CapabilityKind,
    DenyReason, GrantUse, GuidedInvocation, ModelRoundToolCall, ToolExecutionError,
    ToolJournalFinishStatus,
};
use serde_json::{Value, json};

use super::access::ClassifiedAccess;
use super::dispatch::{change_gate, file_observation};
use super::effect::PrepareError;
use super::effect::authority::{AdmissionFields, attention_facts, build_admission_input};
use super::occurrence::occurrence;
use super::{GuidedTools, access, attention, direct_approval, execute, permission_mode};

const EXTERNAL_APPROVED_TEXT: &str = "Approved; run by the external agent";

/// Classifies a mapped external tool call against the turn's current access mode without
/// journaling, executing, or admitting an authority request.
pub(super) async fn classify(
    owner: &GuidedTools,
    invocation: GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
) -> Result<AccessDecision, BtccError> {
    owner.same_turn(invocation)?;
    if change_gate::plan_mode_refuses(owner, &call.name, &call.arguments) {
        return Ok(AccessDecision::Deny(DenyReason::PlanMode));
    }
    permission_mode::in_access(owner, invocation, async {
        let kind = access::gated_kind(owner, call)
            .await
            .map_err(|ToolExecutionError::Integrity(error)| error)?;
        let args = Value::Object(call.arguments.clone());
        let classified = access::decision_for_kind(owner, call, &args, kind).await?;
        Ok(classified.decision)
    })
    .await?
}

/// Starts a guided tool call row for a mapped external call (without emitting `tool.started`)
/// and admits an approval card via Butler's effect, file-observation, or direct-approval path.
/// Closes the row immediately on `Granted` (returning `Ok(None)`) or on non-pending outcomes.
pub(super) async fn admit(
    owner: &GuidedTools,
    invocation: GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
) -> Result<Option<String>, BtccError> {
    owner.same_turn(invocation)?;
    permission_mode::in_access(
        owner,
        invocation,
        Box::pin(async {
            let tool_occurrence = occurrence(&owner.binding.turn_id, 0, call)
                .map_err(super::GuidedToolError::contract)?;
            let call_id = tool_occurrence.call_id.clone();
            let (effective_name, presentation_args, _) = super::discovery::effective(call);
            let kind = access::gated_kind(owner, call)
                .await
                .map_err(|ToolExecutionError::Integrity(error)| error)?;
            let args = Value::Object(call.arguments.clone());
            let classified = access::decision_for_kind(owner, call, &args, kind).await?;
            let input = build_input(owner, call, &call_id, kind, args, &classified).await?;
            execute::start(owner, call, &call_id, &effective_name, &presentation_args)
                .await
                .map_err(|ToolExecutionError::Integrity(error)| error)?;
            match attention::admit(owner, input).await {
                Ok(AuthorityAdmissionResult::Granted) => {
                    finish_approved(owner, &call_id).await?;
                    Ok(None)
                }
                Ok(
                    AuthorityAdmissionResult::Pending { request_ref, .. }
                    | AuthorityAdmissionResult::Allowed { request_ref, .. },
                ) => {
                    execute::remember_provider(owner, &tool_occurrence, &call_id);
                    Ok(Some(request_ref))
                }
                Ok(other) => {
                    let _ =
                        execute::finish(owner, &call_id, ToolJournalFinishStatus::Cancelled, None)
                            .await;
                    admit_error(&other)
                }
                Err(error) => {
                    let _ =
                        execute::finish(owner, &call_id, ToolJournalFinishStatus::Cancelled, None)
                            .await;
                    Err(BtccError::from(error))
                }
            }
        }),
    )
    .await?
}

/// Closes an approved external call's guided tool call row as completed before relaunching.
pub(super) async fn complete(
    owner: &GuidedTools,
    invocation: GuidedInvocation<'_>,
    call_id: &str,
) -> Result<(), BtccError> {
    owner.same_turn(invocation)?;
    finish_approved(owner, call_id).await
}

async fn build_input(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    call_id: &str,
    kind: CapabilityKind,
    args: Value,
    classified: &ClassifiedAccess,
) -> Result<AuthorityAdmissionInput, BtccError> {
    let honor_standing = classified.decision != AccessDecision::Ask(GrantUse::Ignore);
    match attention_facts(owner, call, Some(classified)).await {
        Ok(facts) => Ok(build_admission_input(
            owner,
            AdmissionFields {
                call,
                occurrence: call_id,
                work_id: &facts.work_id,
                plan_revision_id: "",
                action_key: format!("operation:{call_id}"),
                capability: facts.capability,
                target: facts.target,
                normalized_input: facts.input,
                folder_offer: None,
                honor_standing_permission: honor_standing,
                fresh: classified.fresh_reason(),
            },
        )),
        Err(PrepareError::Failed(error)) => Err(error),
        Err(PrepareError::NoAdapter)
            if matches!(
                kind,
                CapabilityKind::FileRead | CapabilityKind::WebRequest { .. }
            ) =>
        {
            let normalized = if kind == CapabilityKind::FileRead {
                file_observation::normalized(owner, call)
                    .map_err(|ToolExecutionError::Integrity(error)| error)?
            } else {
                args
            };
            Ok(file_observation::admission_input(
                owner,
                call,
                call_id,
                &normalized,
                classified.fresh_reason(),
                None,
            ))
        }
        Err(PrepareError::NoAdapter) => {
            Ok(direct_approval::admission_input(owner, call, call_id, args))
        }
    }
}

async fn finish_approved(owner: &GuidedTools, call_id: &str) -> Result<(), BtccError> {
    let result = JsonDocument::from_value(&json!({
        "ok": true,
        "message": EXTERNAL_APPROVED_TEXT
    }))
    .map_err(|error| {
        BtccError::relayed("guided_tool_result_json", error.to_string()).with_source(error)
    })?;
    execute::finish(
        owner,
        call_id,
        ToolJournalFinishStatus::Completed,
        Some(&result),
    )
    .await
    .map_err(|ToolExecutionError::Integrity(error)| error)
}

fn admit_error(admitted: &AuthorityAdmissionResult) -> Result<Option<String>, BtccError> {
    match admitted {
        AuthorityAdmissionResult::Denied { denial_text, .. } => {
            Err(BtccError::relayed("authority_request_denied", *denial_text))
        }
        AuthorityAdmissionResult::Modified { .. } => Err(BtccError::relayed(
            "authority_request_modified",
            "The reviewed operation was modified.",
        )),
        AuthorityAdmissionResult::Unattended => Err(BtccError::relayed(
            "authority_unattended",
            "Approval is required and no user is present.",
        )),
        AuthorityAdmissionResult::Granted
        | AuthorityAdmissionResult::Pending { .. }
        | AuthorityAdmissionResult::Allowed { .. } => Ok(None),
    }
}
