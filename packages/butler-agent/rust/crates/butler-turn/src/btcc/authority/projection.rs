use super::contracts::{
    AuthorityAdmissionResult, AuthorityDecisionResult, AuthorityError, AuthorityRecord,
    AuthorityRequestProjection, AuthorityResult, AuthorityScopeProjection, RequestDecision,
};
use super::{approval, permission};

const COMMAND_DENIAL: &str = "Reviewed command denied. No command was run.";
const EFFECT_DENIAL: &str = "Reviewed operation denied. No change was applied.";

pub(super) fn admission(
    record: &AuthorityRecord,
    collation: &butler_core::locale::LocaleCollation,
) -> AuthorityResult<AuthorityAdmissionResult> {
    match record.decision {
        RequestDecision::Allowed => Ok(AuthorityAdmissionResult::Allowed {
            request_ref: record.request_ref.clone(),
            source_work_id: record.source_work_id.clone(),
            normalized_target: record.normalized_target.clone(),
            normalized_input: serde_json::from_str(&record.normalized_input_json).map_err(
                |source| AuthorityError::policy("authority_request_corrupt").with_source(source),
            )?,
        }),
        RequestDecision::Denied => Ok(AuthorityAdmissionResult::Denied {
            request_ref: record.request_ref.clone(),
            denial_text: if record.category == "reviewed_effect" {
                EFFECT_DENIAL
            } else {
                COMMAND_DENIAL
            },
        }),
        RequestDecision::Modified => Ok(AuthorityAdmissionResult::Modified {
            request_ref: record.request_ref.clone(),
        }),
        RequestDecision::Pending => Ok(AuthorityAdmissionResult::Pending {
            request_ref: record.request_ref.clone(),
            projection: Box::new(request(record, collation)?),
        }),
    }
}
pub(super) fn request(
    record: &AuthorityRecord,
    collation: &butler_core::locale::LocaleCollation,
) -> AuthorityResult<AuthorityRequestProjection> {
    if record.capability == "ask_user" {
        return Ok(AuthorityRequestProjection {
            request_ref: record.request_ref.clone(),
            category: "ask_user".into(),
            reason: record.reason.clone(),
            executable: record.executable.clone(),
            command_count: 1,
            scope: AuthorityScopeProjection {
                title: String::new(),
                description: String::new(),
            },
            source_turn_id: record.source_turn_id.clone(),
            source_session_id: record.source_session_id.clone(),
            source_call_id: record.source_call_id.clone(),
            approval: None,
            question_state: Some(
                if record.decision == RequestDecision::Pending {
                    "pending"
                } else {
                    "deferred"
                }
                .into(),
            ),
            questions: Some(
                serde_json::from_str(&record.normalized_input_json)
                    .map_err(|_| AuthorityError::policy("authority_request_corrupt"))?,
            ),
        });
    }
    let scope = permission::for_record(record, collation)?;
    let input: serde_json::Value =
        serde_json::from_str(&record.normalized_input_json).map_err(|source| {
            AuthorityError::policy("authority_request_corrupt").with_source(source)
        })?;
    let approval = exact_approval(record, &input);
    Ok(AuthorityRequestProjection {
        request_ref: record.request_ref.clone(),
        category: record.category.clone(),
        reason: record.reason.clone(),
        executable: record.executable.clone(),
        command_count: 1,
        scope: AuthorityScopeProjection {
            title: scope.title,
            description: scope.description,
        },
        source_turn_id: record.source_turn_id.clone(),
        source_session_id: record.source_session_id.clone(),
        source_call_id: record
            .source_call_id
            .clone()
            .filter(|value| !value.is_empty()),
        approval: Some(approval),
        questions: None,
        question_state: None,
    })
}
pub(super) fn exact_input_shown(capability: &str, reason: &str, input: &serde_json::Value) -> bool {
    reason == "authority.taintReason"
        && input.as_object().is_some_and(|arguments| {
            crate::btcc::CapabilityKind::of_call(capability, arguments, false)
                .persists_beyond_turn()
        })
}

/// Fresh approval must show the complete public action, not only its target.
pub(in crate::btcc::authority) fn exact_approval(
    record: &AuthorityRecord,
    input: &serde_json::Value,
) -> approval::AuthorityApproval {
    let facts = approval::ApprovalFacts {
        capability: &record.capability,
        target: &record.normalized_target,
        input,
        workspace: &record.workspace_path,
    };
    let mut approval = approval::summarize(facts);
    let mut operation = approval::exact_operation(facts);
    apply_offer(record, &mut operation);
    if record.reason == "authority.folderAskReason" {
        // A saved ask outranks prefix rules in its folder; offering one would promise nothing.
        operation.rule_prefixes = None;
    }
    if operation.read_folders.is_none()
        && operation.write_folders.is_none()
        && operation.command_folders.is_none()
        && (!record.reusable || record.reason == "authority.taintReason")
    {
        operation.allow_conversation = Some(false);
    }
    if exact_input_shown(&record.capability, &record.reason, input) {
        // The exact call input, never redacted: the approver must see what will persist.
        approval.examples.push(input.to_string());
        approval.examples_truncated.push(false);
    }
    approval.operation = Some(operation);
    if record.capability == "create_automation" {
        approval.schedule = Some(approval::schedule(input));
    } else if record.capability == "update_automation" {
        approval.schedule = Some(approval::schedule_update(input));
    } else if record.capability == "delete_automation" {
        approval.schedule = input
            .get("schedule")
            .and_then(|value| serde_json::from_value(value.clone()).ok());
    }
    approval
}

/// The record's host-derived folder offer, never the input's.
/// A command card that offers its folder saves only the folder, not command prefixes.
fn apply_offer(record: &AuthorityRecord, operation: &mut approval::ApprovalOperation) {
    let Some(offer) = &record.folder_offer else {
        return;
    };
    let folders = Some(offer.folders.clone());
    match offer.kind.as_str() {
        "read_folder" => operation.read_folders = folders,
        "write_folder" => operation.write_folders = folders,
        "command_folder" => {
            let some = |folders: &Vec<String>| (!folders.is_empty()).then(|| folders.clone());
            operation.command_folders = some(&offer.folders);
            operation.read_folders = some(&offer.read_folders);
            operation.rule_prefixes = None;
        }
        _ => {}
    }
}

pub(super) fn decision(record: &AuthorityRecord) -> AuthorityResult<AuthorityDecisionResult> {
    if record.decision == RequestDecision::Pending {
        return Err(AuthorityError::policy("authority_request_not_decided"));
    }
    Ok(AuthorityDecisionResult {
        request_ref: record.request_ref.clone(),
        owner_session_id: record.owner_session_id.clone(),
        source_turn_id: record.source_turn_id.clone(),
        source_work_id: record.source_work_id.clone(),
        schedule_client_message_id: record.schedule_client_message_id.clone(),
        schedule_input_text: record.schedule_input_text.clone(),
        model_ref: record.model_ref.clone(),
        reasoning_effort: record.reasoning_effort.clone(),
        decision: record.decision,
        question_followup: (record.capability == "ask_user")
            .then(|| {
                record
                    .outcome_receipt_json
                    .as_ref()
                    .map(|response| format!("{}\n{response}", record.normalized_input_json))
            })
            .flatten(),
    })
}
