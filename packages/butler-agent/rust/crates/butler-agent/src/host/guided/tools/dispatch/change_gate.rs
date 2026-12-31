//! Protect the user's open Work and refuse changes before approval or effect preparation.
//! Plan-mode turns cannot make changes, and Stewards need an accepted Plan.
use super::GuidedTools;
use butler_core::tool_protocol::ToolName;
use butler_turn::btcc::{
    AccessDecision, AccessMode, AccessRequest, BtccError, CapabilityKind, DenyReason,
    ModelRoundToolCall, PLAN_MODE_REFUSAL, TargetScope, ToolExecutionError, TurnTaint, decide,
};
use serde_json::{Map, Value};

/// `tool_call` itself passes: its inner call is checked with its repaired arguments.
pub(in crate::host::guided::tools) async fn check(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
) -> Result<(), ToolExecutionError> {
    let (name, arguments) = (call.name.as_str(), &call.arguments);
    if plan_mode_refuses(owner, name, arguments) {
        return Err(plan_mode_refusal());
    }
    if (name == ToolName::StartWork
        || name == ToolName::ReplaceWorkPlan
            && arguments.get("start_new").and_then(Value::as_bool) == Some(true))
        && owner
            .work
            .users_work_open()
            .await
            .map_err(ToolExecutionError::Integrity)?
    {
        return Err(ToolExecutionError::Integrity(BtccError::relayed(
            "user_work_open",
            "The user's Work in this conversation is still open, so this turn cannot start its own here. Nothing was changed. Call delegate_to_steward with this request; the Steward keeps its own Work.",
        )));
    }
    if !mutating(name, arguments, owner.catalog.steward_plan_effect(name)) {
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

/// Whether the turn's plan mode refuses this call. Plan mode never allows more than
/// the chat's own permission level; it only refuses what could change something.
fn plan_mode_refuses(owner: &GuidedTools, name: &str, args: &Map<String, Value>) -> bool {
    if !owner.binding.plan_mode {
        return false;
    }
    let kind = CapabilityKind::of_call(name, args, false);
    if name == "run_command" {
        return args.get("background").and_then(Value::as_bool) == Some(true)
            || !contained_observation(kind);
    }
    if name == "browser_act" {
        return acts_on_page(args);
    }
    owner.catalog.declares_change(name)
        || !matches!(kind, CapabilityKind::Exempt(_))
            && matches!(read_only_decision(kind), AccessDecision::Deny(_))
}

/// The plan-mode check of a command once its final kind is known.
pub(in crate::host::guided::tools) fn plan_mode_refuses_command(
    owner: &GuidedTools,
    kind: CapabilityKind,
) -> bool {
    owner.binding.plan_mode && !contained_observation(kind)
}

pub(in crate::host::guided::tools) fn plan_mode_refusal() -> ToolExecutionError {
    ToolExecutionError::Integrity(BtccError::relayed(
        "plan_mode_no_changes",
        PLAN_MODE_REFUSAL,
    ))
}

fn contained_observation(kind: CapabilityKind) -> bool {
    kind == CapabilityKind::CommandObservation { sandboxed: true }
}

fn read_only_decision(kind: CapabilityKind) -> AccessDecision {
    decide(
        &AccessMode::ReadOnly,
        AccessRequest {
            kind,
            scope: TargetScope::NoTarget,
            taint: TurnTaint::Clean,
        },
    )
}

/// Pointer/keyboard input can change page state even without a commit.
/// Only explicit observation/navigation actions are known to inspect.
fn acts_on_page(args: &Map<String, Value>) -> bool {
    args.get("steps")
        .and_then(Value::as_array)
        .is_none_or(|steps| {
            steps.iter().any(|step| {
                step["commits"] == true
                    || !matches!(
                        step["action"].as_str(),
                        Some("scroll" | "hover" | "wait" | "back" | "forward" | "reload")
                    )
            })
        })
}

fn mutating(name: &str, args: &Map<String, Value>, catalog_effect: bool) -> bool {
    if name == "run_command" {
        return !matches!(
            CapabilityKind::of_call(name, args, false),
            CapabilityKind::CommandObservation { .. }
        );
    }
    if name == "browser_act" {
        return acts_on_page(args);
    }
    catalog_effect
        || matches!(
            read_only_decision(CapabilityKind::of_call(name, args, false)),
            AccessDecision::Deny(
                DenyReason::ReadOnly | DenyReason::FullAccessRequired | DenyReason::UserRule
            )
        )
}
