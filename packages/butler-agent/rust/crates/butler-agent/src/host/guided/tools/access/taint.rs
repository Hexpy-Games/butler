use super::GuidedTools;
use butler_turn::btcc::{
    AccessDecision, AccessMode, BtccError, CapabilityKind, CommandSandbox, GrantUse,
    ModelRoundToolCall, RuleVerdict, TurnTaint, joins_commands,
};
use serde_json::Value;

/// After outside content, a prefix rule covers more than one command outside isolation
/// only when the user already allowed this exact line in the conversation; another
/// command joined to an allowed one is not what the user allowed.
/// An unattended run has no conversation rules, so it has no such lines either.
pub(super) async fn joined_line(
    owner: &GuidedTools,
    kind: CapabilityKind,
    line: Option<&str>,
    verdict: RuleVerdict,
) -> Result<RuleVerdict, BtccError> {
    if verdict == RuleVerdict::Allow
        && matches!(
            kind,
            CapabilityKind::CommandMutation {
                sandbox: CommandSandbox::Disabled | CommandSandbox::Declined,
            }
        )
        && owner.taint() != TurnTaint::Clean
        && let Some(line) = line.filter(|line| {
            joins_commands(
                line,
                butler_platform::command_sandbox::quoted_operators_are_text(),
            )
        })
        && (owner.unattended()
            || !owner
                .authority
                .line_allowed(owner.binding.owner_session_id.clone(), line.to_owned())
                .await?)
    {
        return Ok(RuleVerdict::NoRule);
    }
    Ok(verdict)
}

pub(super) fn signin_taint(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    args: &Value,
    mut decision: AccessDecision,
) -> AccessDecision {
    if matches!(
        call.name.as_str(),
        "create_automation" | "update_automation"
    ) && owner.taint() == TurnTaint::External
        && ["browser_signin", "browser_payment"]
            .iter()
            .any(|key| args[*key] == true)
        && !matches!(decision, AccessDecision::Deny(_))
    {
        decision = AccessDecision::Ask(GrantUse::Ignore);
    }
    decision
}

/// After outside content a network command asks even where the mode would run it,
/// unless a grant covers it.
pub(super) fn remote_taint(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    decision: AccessDecision,
) -> AccessDecision {
    let mode = owner.access_mode();
    if call.name == "run_command"
        && call.arguments.get("state_effect").and_then(Value::as_str) == Some("remote_observation")
        && owner.taint() == TurnTaint::External
        && mode != AccessMode::FullAccess
        && decision == AccessDecision::Allow
    {
        AccessDecision::Ask(GrantUse::ThisTurn)
    } else {
        decision
    }
}
