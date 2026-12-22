//! Refuse changes before approval or effect preparation until this Plan is accepted.
use super::GuidedTools;
use butler_turn::btcc::{
    AccessDecision, AccessMode, AccessRequest, BtccError, CapabilityKind, DenyReason,
    ModelRoundToolCall, TargetScope, ToolExecutionError, TurnTaint, decide,
};
use serde_json::{Map, Value};

pub(in crate::host::guided::tools) async fn check(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
) -> Result<(), ToolExecutionError> {
    let (name, arguments, _) = super::super::discovery::effective(call);
    let arguments = arguments.as_object().unwrap_or(&call.arguments);
    if !mutating(&name, arguments, owner.catalog.steward_plan_effect(&name)) {
        return Ok(());
    }
    if owner
        .subsessions
        .steward_plan_ready(&owner.binding.source_session_id, &owner.binding.turn_id)
        .await
        .map_err(ToolExecutionError::Integrity)?
        == Some(false)
    {
        return Err(ToolExecutionError::Integrity(BtccError::relayed(
            "steward_plan_review_required",
            "Record your Plan with replace_work_plan and accept it with record_work_review (subject plan) before this change. Until then, inspect with read_file, list_files, grep_files or a read_only command (commands run in the sandbox where the host has one); mutation and remote_observation commands, including writes to outside folders declared in `folders`, count as changes. Nothing was changed.",
        )));
    }
    Ok(())
}

fn mutating(name: &str, args: &Map<String, Value>, catalog_effect: bool) -> bool {
    if name == "run_command" {
        return !matches!(
            CapabilityKind::of_call(name, args, false),
            CapabilityKind::CommandObservation { .. }
        );
    }
    if name == "browser_act" {
        // Pointer/keyboard input can change page state even without a commit.
        // Only explicit observation/navigation actions are known to inspect.
        return args
            .get("steps")
            .and_then(Value::as_array)
            .is_none_or(|steps| {
                steps.iter().any(|step| {
                    step["commits"] == true
                        || !matches!(
                            step["action"].as_str(),
                            Some("scroll" | "hover" | "wait" | "back" | "forward" | "reload")
                        )
                })
            });
    }
    let decision = decide(
        &AccessMode::ReadOnly,
        AccessRequest {
            kind: CapabilityKind::of_call(name, args, false),
            scope: TargetScope::NoTarget,
            taint: TurnTaint::Clean,
        },
    );
    catalog_effect
        || matches!(
            decision,
            AccessDecision::Deny(
                DenyReason::ReadOnly | DenyReason::FullAccessRequired | DenyReason::UserRule
            )
        )
}
