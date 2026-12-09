//! Access classification and authority admission for external runner built-in tool calls.

use butler_turn::btcc::{
    AccessDecision, AuthorityAdmissionResult, BtccError, CapabilityKind, GrantUse,
    GuidedInvocation, ModelRoundToolCall, ToolExecutionError,
};
use serde_json::Value;

use super::dispatch::file_observation;
use super::effect::PrepareError;
use super::effect::authority::{AdmissionFields, attention_facts, build_admission_input};
use super::{GuidedTools, access, attention, direct_approval, permission_mode};

/// Classifies a mapped external tool call against the turn's current access mode without
/// journaling, executing, or admitting an authority request.
pub(super) async fn classify(
    owner: &GuidedTools,
    invocation: GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
) -> Result<AccessDecision, BtccError> {
    owner.same_turn(invocation)?;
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

/// Admits an approval card for a mapped external tool call using Butler's own effect,
/// file-observation, or direct-approval admission path. Never writes a journal row
/// or emits `tool.started`. Returns `Ok(None)` when a standing grant already covers it.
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
            let kind = access::gated_kind(owner, call)
                .await
                .map_err(|ToolExecutionError::Integrity(error)| error)?;
            let args = Value::Object(call.arguments.clone());
            let classified = access::decision_for_kind(owner, call, &args, kind).await?;
            let honor_standing = classified.decision != AccessDecision::Ask(GrantUse::Ignore);
            let input = match attention_facts(owner, call, Some(&classified)).await {
                Ok(facts) => build_admission_input(
                    owner,
                    AdmissionFields {
                        call,
                        occurrence: &call.id,
                        work_id: &facts.work_id,
                        plan_revision_id: "",
                        action_key: format!("operation:{}", call.id),
                        capability: facts.capability,
                        target: facts.target,
                        normalized_input: facts.input,
                        honor_standing_permission: honor_standing,
                        unsandboxed: classified.unsandboxed,
                    },
                ),
                Err(PrepareError::Failed(error)) => return Err(error),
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
                    file_observation::admission_input(
                        owner,
                        call,
                        &call.id,
                        &normalized,
                        classified.unsandboxed,
                    )
                }
                Err(PrepareError::NoAdapter) => {
                    direct_approval::admission_input(owner, call, &call.id, args)
                }
            };
            admit_outcome(
                attention::admit(owner, input)
                    .await
                    .map_err(BtccError::from)?,
            )
        }),
    )
    .await?
}

fn admit_outcome(admitted: AuthorityAdmissionResult) -> Result<Option<String>, BtccError> {
    match admitted {
        AuthorityAdmissionResult::Granted => Ok(None),
        AuthorityAdmissionResult::Pending { request_ref, .. }
        | AuthorityAdmissionResult::Allowed { request_ref, .. } => Ok(Some(request_ref)),
        AuthorityAdmissionResult::Denied { denial_text, .. } => {
            Err(BtccError::relayed("authority_request_denied", denial_text))
        }
        AuthorityAdmissionResult::Modified { .. } => Err(BtccError::relayed(
            "authority_request_modified",
            "The reviewed operation was modified.",
        )),
        AuthorityAdmissionResult::Unattended => Err(BtccError::relayed(
            "authority_unattended",
            "Approval is required and no user is present.",
        )),
    }
}
