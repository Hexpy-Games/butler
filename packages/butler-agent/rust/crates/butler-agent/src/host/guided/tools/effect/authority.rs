//! One admitted, durable authority occurrence gates persistent Effects.

use butler_core::tool_protocol::ToolName;
use serde_json::{Map, Value, json};

use butler_core::json::JsonDocument;
use butler_turn::btcc::{
    AccessDecision, AuthorityAdmissionInput, AuthorityAdmissionResult, AuthorityExecutionInput,
    AuthorityOutcomeInput, EffectAdapter, EffectOutcome, FolderOffer, ModelRoundToolCall,
    TurnTaint, WorkView, effect_input_sha256,
};

use super::{GuidedTools, ToolExecutionError, ordinary, wire_error};

pub(super) enum Gate {
    Return(JsonDocument),
    Execute(Option<Approved>),
}

pub(super) struct Approved {
    request_ref: String,
    source_work_id: String,
}

fn error(code: &str, message: &str) -> Result<Gate, ToolExecutionError> {
    ordinary(code, message, None).map(Gate::Return)
}

fn public_action_title(call: &ModelRoundToolCall) -> Option<String> {
    if call.name != ToolName::RunCommand {
        return None;
    }
    action_title(&call.arguments)
}

/// A command's `summary` argument, when it is fit to show.
pub(in crate::host::guided) fn action_title(args: &Map<String, Value>) -> Option<String> {
    let raw = args.get("summary")?.as_str()?;
    let raw = butler_core::public_text::trim_js_whitespace(raw);
    if raw.is_empty() || raw.contains(['\n', '\r']) || raw.chars().count() > 32 {
        return None;
    }
    let title = butler_core::public_text::sanitize_public_text(raw, "");
    let title = butler_core::public_text::trim_js_whitespace(&title);
    (!title.is_empty() && title.chars().count() <= 32).then(|| title.to_owned())
}

pub(super) async fn gate(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    (occurrence, decision, fresh, folder_offer): (
        &str,
        AccessDecision,
        Option<&'static str>,
        Option<FolderOffer>,
    ),
    work: &WorkView,
    target: &str,
    input: &Value,
    adapter: &dyn EffectAdapter,
) -> Result<Gate, ToolExecutionError> {
    let normalized_target = match adapter.normalize_target(target) {
        Ok(value) => value,
        Err(failure) => return error(failure.code(), failure.message()),
    };
    let normalized_input = match adapter.normalize_input(input) {
        Ok(value) => value,
        Err(failure) => return error(failure.code(), failure.message()),
    };
    let operation = ReviewedOperation {
        plan_revision_id: "",
        action_key: format!("operation:{occurrence}"),
        normalized_target,
        normalized_input,
        folder_offer,
        adapter,
        honor_standing_permission: decision
            != butler_turn::btcc::AccessDecision::Ask(butler_turn::btcc::GrantUse::Ignore),
        fresh,
    };
    let resume_ref = owner.binding.authority_request_ref.as_deref().filter(|_| {
        owner.binding.authority_source_call_id.as_deref() == Some(occurrence)
            && !*owner.authority_consumed.lock()
    });
    if let Some(request_ref) = resume_ref {
        return resume(owner, occurrence, work, request_ref, &operation).await;
    }
    admit(owner, call, occurrence, work, operation).await
}

struct ReviewedOperation<'a> {
    plan_revision_id: &'a str,
    action_key: String,
    normalized_target: String,
    normalized_input: Value,
    folder_offer: Option<FolderOffer>,
    adapter: &'a dyn EffectAdapter,
    honor_standing_permission: bool,
    fresh: Option<&'static str>,
}

pub(in crate::host::guided::tools) struct PreparedAttentionFacts {
    pub work_id: String,
    pub capability: String,
    pub target: String,
    pub input: Value,
}

/// Prepares and normalizes an effect's capability, target, and input for an approval card.
pub(in crate::host::guided::tools) async fn attention_facts(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    classified: Option<&super::super::access::ClassifiedAccess>,
) -> Result<PreparedAttentionFacts, super::PrepareError> {
    let work = owner
        .work
        .bound_work()
        .await
        .map_err(super::PrepareError::Failed)?
        .unwrap_or_else(|| super::runtime_work::untracked(owner));
    let occurrence =
        butler_turn::btcc::digest_identity(&Value::Object(call.arguments.clone()).to_string());
    let mut scope = super::command_scope(owner, tokio_util::sync::CancellationToken::new());
    if let Some(access) = classified {
        scope.target_scope = access.scope;
        scope.allowed_folders.clone_from(&access.allowed_folders);
    }
    let (target, input, adapter) = super::prepare(
        owner,
        call,
        &occurrence,
        (scope, super::Contained::default()),
        &work,
    )
    .await?;
    let target = adapter.normalize_target(&target).map_err(|error| {
        super::PrepareError::Failed(butler_turn::btcc::BtccError::relayed(
            error.code().to_owned(),
            error.message().to_owned(),
        ))
    })?;
    let input = adapter.normalize_input(&input).map_err(|error| {
        super::PrepareError::Failed(butler_turn::btcc::BtccError::relayed(
            error.code().to_owned(),
            error.message().to_owned(),
        ))
    })?;
    Ok(PreparedAttentionFacts {
        work_id: work.work_id,
        capability: adapter.capability().to_owned(),
        target,
        input,
    })
}

pub(in crate::host::guided::tools) struct AdmissionFields<'a> {
    pub call: &'a ModelRoundToolCall,
    pub occurrence: &'a str,
    pub work_id: &'a str,
    pub plan_revision_id: &'a str,
    pub action_key: String,
    pub capability: String,
    pub target: String,
    pub normalized_input: Value,
    pub folder_offer: Option<FolderOffer>,
    pub honor_standing_permission: bool,
    pub fresh: Option<&'static str>,
}

pub(in crate::host::guided::tools) fn build_admission_input(
    owner: &GuidedTools,
    fields: AdmissionFields<'_>,
) -> AuthorityAdmissionInput {
    AuthorityAdmissionInput {
        public_action_title: if let Some(reason) = fields.fresh {
            Some(reason.into())
        } else if fields.honor_standing_permission
            || (!owner.binding.turn_guard.user_started && owner.taint() == TurnTaint::Clean)
        {
            public_action_title(fields.call)
        } else {
            Some("authority.taintReason".into())
        },
        owner_session_id: owner.binding.owner_session_id.clone(),
        source_session_id: owner.binding.source_session_id.clone(),
        source_turn_id: owner.binding.turn_id.clone(),
        operation_occurrence_id: Some(fields.occurrence.to_owned()),
        source_work_id: fields.work_id.to_owned(),
        workspace_path: owner.active_workspace_path().to_string_lossy().into_owned(),
        plan_revision_id: fields.plan_revision_id.to_owned(),
        action_key: fields.action_key,
        authority_generation: 1,
        capability: fields.capability,
        target: fields.target,
        model_ref: owner.binding.model_ref.clone(),
        reasoning_effort: owner.binding.reasoning_effort.clone(),
        category: (fields.call.name != ToolName::RunCommand).then(|| "reviewed_effect".to_owned()),
        normalized_input: fields.normalized_input,
        folder_offer: fields.folder_offer,
        honor_standing_permission: fields.honor_standing_permission,
        unattended: owner.unattended(),
    }
}

async fn admit(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    occurrence: &str,
    work: &WorkView,
    operation: ReviewedOperation<'_>,
) -> Result<Gate, ToolExecutionError> {
    let ReviewedOperation {
        plan_revision_id,
        action_key,
        normalized_target,
        normalized_input,
        folder_offer,
        adapter,
        honor_standing_permission,
        fresh,
    } = operation;
    let subject = grant_subject(call, &normalized_target);
    let input = build_admission_input(
        owner,
        AdmissionFields {
            call,
            occurrence,
            work_id: &work.work_id,
            plan_revision_id,
            action_key,
            capability: adapter.capability().to_owned(),
            target: normalized_target,
            normalized_input,
            folder_offer,
            honor_standing_permission,
            fresh,
        },
    );
    let admitted = match super::super::attention::admit(owner, input).await {
        Ok(value) => value,
        Err(failure) => {
            return error(
                failure.code(),
                "The command authority identity could not be admitted.",
            );
        }
    };
    match admitted {
        AuthorityAdmissionResult::Granted => Ok(Gate::Execute(None)),
        AuthorityAdmissionResult::Pending { request_ref, .. }
        | AuthorityAdmissionResult::Allowed { request_ref, .. } => {
            let body = json!({"ok":true,"authority_pending":true,"request_ref":request_ref,
                "status":"awaiting_allow","message":"This reviewed operation is waiting for Allow before dispatch."});
            JsonDocument::from_value(&body)
                .map(Gate::Return)
                .map_err(wire_error)
        }
        AuthorityAdmissionResult::Denied { denial_text, .. } => {
            let body = json!({"ok":false,"error":{"code":"authority_request_denied",
                "message":denial_text,"next_action":"Report the denial or choose a non-effectful alternative."}});
            JsonDocument::from_value(&body)
                .map(Gate::Return)
                .map_err(wire_error)
        }
        AuthorityAdmissionResult::Modified { .. } => error(
            "authority_request_modified",
            "The reviewed command was replaced before it could run.",
        ),
        AuthorityAdmissionResult::Unattended => {
            super::super::turn_guard::unattended_result(owner, adapter.capability(), &subject)
                .map(Gate::Return)
        }
    }
}

/// What a grant for this operation would name: the executable of a command,
/// else the operation's target.
fn grant_subject(call: &ModelRoundToolCall, target: &str) -> String {
    if call.name == ToolName::RunCommand
        && let Some(executable) = call
            .arguments
            .get("command")
            .and_then(Value::as_str)
            .and_then(|command| command.split_whitespace().next())
    {
        return executable.to_owned();
    }
    target.to_owned()
}

pub(super) async fn settle(
    owner: &GuidedTools,
    approved: Approved,
    outcome: &EffectOutcome,
) -> Result<Option<JsonDocument>, ToolExecutionError> {
    let (status, receipt) = match outcome {
        EffectOutcome::Applied { receipt, .. } => {
            let Some(attempt) = receipt
                .dispatch_attempt
                .as_ref()
                .and_then(Value::as_i64)
                .filter(|n| *n > 0)
            else {
                return invalid();
            };
            if !valid_effect(&receipt.effect_id, &receipt.identity_sha256)
                || receipt.receipt_id
                    != format!("guided-effect-receipt-{}", receipt.identity_sha256)
            {
                return invalid();
            }
            (
                "applied",
                Some(json!({"schema":"butler.authority-outcome-receipt.v1",
                "outcome":"applied","evidenceRef":format!("authority-evidence-{}",receipt.identity_sha256),
                "journalEffectId":receipt.effect_id,"dispatchAttempt":attempt})),
            )
        }
        EffectOutcome::Rejected(_) | EffectOutcome::Failed(_) => ("failed", None),
        EffectOutcome::Uncertain {
            evidence: Some(evidence),
            ..
        } => {
            if !valid_effect(&evidence.effect_id, &evidence.identity_sha256)
                || evidence.dispatch_attempt <= 0
                || !matches!(
                    evidence.error_code.as_str(),
                    "effect_work_plan_missing"
                        | "effect_plan_review_required"
                        | "effect_action_not_found"
                        | "effect_action_ambiguous"
                        | "effect_request_invalid"
                        | "effect_identity_conflict"
                        | "effect_access_denied"
                        | "effect_cancelled"
                        | "effect_dispatch_failed"
                        | "effect_reconciliation_required"
                        | "effect_journal_conflict"
                )
            {
                return invalid();
            }
            (
                "uncertain",
                Some(json!({"schema":"butler.authority-outcome-receipt.v1",
                "outcome":"uncertain","evidenceRef":format!("authority-evidence-{}",evidence.identity_sha256),
                "journalEffectId":evidence.effect_id,"dispatchAttempt":evidence.dispatch_attempt,
                "errorCode":evidence.error_code})),
            )
        }
        EffectOutcome::Uncertain { evidence: None, .. } => return invalid(),
    };
    owner
        .authority
        .record_outcome(AuthorityOutcomeInput {
            request_ref: approved.request_ref,
            owner_session_id: owner.binding.owner_session_id.clone(),
            source_work_id: approved.source_work_id,
            status: status.to_owned(),
            receipt,
        })
        .await
        .map_err(|failure| ToolExecutionError::Integrity(failure.into()))?;
    *owner.authority_consumed.lock() = true;
    Ok(None)
}

fn invalid() -> Result<Option<JsonDocument>, ToolExecutionError> {
    ordinary(
        "authority_outcome_receipt_invalid",
        "The command outcome could not be recorded.",
        None,
    )
    .map(Some)
}

fn valid_effect(effect_id: &str, identity: &str) -> bool {
    fn sha(value: &str) -> bool {
        value.len() == 64
            && value
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    }
    sha(identity) && effect_id.strip_prefix("guided-effect-").is_some_and(sha)
}

async fn resume(
    owner: &GuidedTools,
    occurrence: &str,
    work: &WorkView,
    request_ref: &str,
    operation: &ReviewedOperation<'_>,
) -> Result<Gate, ToolExecutionError> {
    let ReviewedOperation {
        plan_revision_id,
        action_key,
        normalized_target,
        normalized_input,
        folder_offer: _,
        adapter,
        honor_standing_permission: _,
        fresh: _,
    } = operation;
    let execution = match owner
        .authority
        .execution(AuthorityExecutionInput {
            owner_session_id: owner.binding.owner_session_id.clone(),
            request_ref: request_ref.to_owned(),
            source_session_id: Some(owner.binding.source_session_id.clone()),
            client_message_id: None,
            turn_id: owner.binding.turn_id.clone(),
        })
        .await
    {
        Ok(value) => value,
        Err(failure) => {
            return error(
                failure.code(),
                "The permission does not belong to this operation.",
            );
        }
    };
    if execution.source_work_id != work.work_id
        || execution.workspace_path != owner.active_workspace_path().to_string_lossy()
        || execution.source_call_id.as_deref() != Some(occurrence)
        || execution.decision != butler_turn::btcc::RequestDecision::Allowed
        || execution.capability != adapter.capability()
        || execution.normalized_target != *normalized_target
        || effect_input_sha256(&execution.normalized_input)
            .ok()
            .zip(effect_input_sha256(normalized_input).ok())
            .is_none_or(|(stored, current)| stored != current)
        || execution.plan_revision_id != *plan_revision_id
        || execution.action_key != *action_key
    {
        return error(
            "authority_request_identity_mismatch",
            "The stored command identity changed before execution.",
        );
    }
    Ok(Gate::Execute(Some(Approved {
        request_ref: request_ref.to_owned(),
        source_work_id: work.work_id.clone(),
    })))
}
