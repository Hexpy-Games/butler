use super::GuidedTools;
use butler_turn::btcc::{
    AccessDecision, AccessMode, CapabilityKind, CommandSandbox, GrantUse, ModelRoundToolCall,
    TurnTaint,
};
use serde_json::Value;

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

/// Standing permissions do not cover a remote command after outside content.
/// A grant given in this turn after the outside content covers the identical command
/// only where the mode would run that command without a card if no outside content
/// had been read.
/// A file the command runs can change after the card, so a grant must not open
/// anything the mode would ask about.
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
        && !matches!(decision, AccessDecision::Deny(_))
    {
        AccessDecision::Ask(if decision == AccessDecision::Allow {
            GrantUse::ThisTurn
        } else {
            GrantUse::Ignore
        })
    } else {
        decision
    }
}

/// After external content, a command that runs uncontained (`sandbox:
/// "none"`, or an ungrantable working folder) always asks, and no standing
/// permission or prefix rule covers it. Reads the request kind only.
pub(super) fn uncontained_taint(
    owner: &GuidedTools,
    kind: CapabilityKind,
    decision: AccessDecision,
) -> AccessDecision {
    if kind
        == (CapabilityKind::CommandMutation {
            sandbox: CommandSandbox::Declined,
        })
        && owner.taint() != TurnTaint::Clean
        && owner.access_mode() != AccessMode::FullAccess
        && !matches!(decision, AccessDecision::Deny(_))
    {
        AccessDecision::Ask(GrantUse::Ignore)
    } else {
        decision
    }
}
