use super::{GuidedTools, dispatch::encoded};
use butler_core::json::JsonDocument;
use butler_turn::btcc::{
    AuthorityAdmissionInput, AuthorityAdmissionResult, AuthorityExecutionInput,
    AuthorityOutcomeInput, ModelRoundToolCall, RequestDecision, ToolExecutionError, TurnTaint,
    proposal_shape,
};
use serde_json::{Value, json};

mod folder_access;

/// What a proposal opens: a card for `target` with `input`, or a refusal returned as the tool result.
pub(super) enum Prepared {
    Card { target: String, input: Value },
    Refused(Value),
}

pub(super) fn invalid(code: &str) -> Value {
    json!({"ok":false,"error":{"code":"invalid_arguments","message":code}})
}

const UNTRUSTED: &str = "This turn started from outside content, so it can't propose permission rules. The user can ask for the rule in their own message.";

pub(super) async fn execute(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    occurrence: &str,
) -> Result<JsonDocument, ToolExecutionError> {
    if owner.unattended() {
        return encoded(&json!({"ok":false,"error":{"code":"unavailable_unattended"}}));
    }
    if super::access::resumes(owner, occurrence) {
        return resume(owner, call, occurrence).await;
    }
    if owner.taint() == TurnTaint::ConnectorEvent {
        return encoded(
            &json!({"ok":false,"error":{"code":"rule_proposal_untrusted_turn","message":UNTRUSTED}}),
        );
    }
    let args = &call.arguments;
    let text = |key| args.get(key).and_then(Value::as_str).unwrap_or_default();
    let (kind, pattern, scope, reason) =
        (text("kind"), text("pattern"), text("scope"), text("reason"));
    if !matches!(scope, "conversation" | "always")
        || pattern.is_empty()
        || pattern.chars().count() > 300
        || reason.chars().count() > 200
        || !args.get("reason").is_some_and(Value::is_string)
    {
        return encoded(&invalid("rule_shape_invalid"));
    }
    let prepared = if kind == "folder_access" {
        folder_access::prepare(owner, args, pattern, scope, reason).await?
    } else {
        existing_input(owner, args, kind, pattern, scope, reason).await?
    };
    match prepared {
        Prepared::Card { target, input } => admit(owner, call, occurrence, target, input).await,
        Prepared::Refused(result) => encoded(&result),
    }
}

async fn existing_input(
    owner: &GuidedTools,
    args: &serde_json::Map<String, Value>,
    kind: &str,
    pattern: &str,
    scope: &str,
    reason: &str,
) -> Result<Prepared, ToolExecutionError> {
    let Some(effect @ ("allow" | "deny")) = args.get("effect").and_then(Value::as_str) else {
        return Ok(Prepared::Refused(invalid("rule_shape_invalid")));
    };
    let pattern = match proposal_shape(effect, kind, pattern, scope) {
        Ok(Some(prefix)) => prefix,
        Ok(None) => match owner
            .allowed_folder(pattern.to_owned(), false)
            .await
            .map_err(ToolExecutionError::Integrity)?
        {
            Ok(path) => path.to_string_lossy().into_owned(),
            Err(refusal) => return Ok(Prepared::Refused(invalid(refusal.code()))),
        },
        Err(code) => return Ok(Prepared::Refused(invalid(code))),
    };
    let input =
        json!({"effect":effect,"kind":kind,"pattern":pattern,"scope":scope,"reason":reason});
    Ok(Prepared::Card {
        target: pattern,
        input,
    })
}

async fn admit(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    occurrence: &str,
    target: String,
    input: Value,
) -> Result<JsonDocument, ToolExecutionError> {
    let admitted = super::attention::admit(
        owner,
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
            target,
            normalized_input: input,
            folder_offer: None,
            model_ref: owner.binding.model_ref.clone(),
            reasoning_effort: owner.binding.reasoning_effort.clone(),
            category: Some("reviewed_effect".into()),
            public_action_title: (owner.taint() != TurnTaint::Clean)
                .then(|| "authority.taintReason".into()),
            turn_action: None,
            honor_standing_permission: false,
            unattended: false,
        },
    )
    .await
    .map_err(|error| ToolExecutionError::Integrity(error.into()))?;
    encoded(&match admitted {
        AuthorityAdmissionResult::Pending { request_ref, .. }
        | AuthorityAdmissionResult::Allowed { request_ref, .. } => {
            json!({"ok":true,"authority_pending":true,"request_ref":request_ref,"status":"awaiting_allow"})
        }
        _ => json!({"ok":false,"error":{"code":"authority_request_denied"}}),
    })
}

async fn resume(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    occurrence: &str,
) -> Result<JsonDocument, ToolExecutionError> {
    let request_ref = owner
        .binding
        .authority_request_ref
        .clone()
        .unwrap_or_default();
    let stored = owner
        .authority
        .execution(AuthorityExecutionInput {
            owner_session_id: owner.binding.owner_session_id.clone(),
            request_ref: request_ref.clone(),
            source_session_id: Some(owner.binding.source_session_id.clone()),
            client_message_id: None,
            turn_id: owner.binding.turn_id.clone(),
        })
        .await
        .map_err(|error| ToolExecutionError::Integrity(error.into()))?;
    if stored.decision != RequestDecision::Allowed
        || stored.capability != call.name
        || stored.source_call_id.as_deref() != Some(occurrence)
    {
        return encoded(&json!({"ok":false,"error":{"code":"authority_request_denied"}}));
    }
    owner
        .authority
        .record_outcome(AuthorityOutcomeInput {
            request_ref,
            owner_session_id: owner.binding.owner_session_id.clone(),
            source_work_id: String::new(),
            status: "applied".into(),
            receipt: None,
        })
        .await
        .map_err(|error| ToolExecutionError::Integrity(error.into()))?;
    *owner.authority_consumed.lock() = true;
    if let Some(result) = folder_access::resumed(owner, &stored.normalized_input).await? {
        return encoded(&result);
    }
    encoded(&json!({"ok":true,"status":"added"}))
}
