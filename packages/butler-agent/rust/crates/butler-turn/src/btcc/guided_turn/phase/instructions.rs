use std::collections::HashMap;
use std::sync::OnceLock;

use super::super::work::GuidedPreparationError;
use super::policy::{GuidedExecutionPolicy, PolicyRole};
use super::selection::{GuidedPhase, SurfaceMode};

static PREFIXES: OnceLock<HashMap<String, String>> = OnceLock::new();

pub(super) fn prefix(
    mode: SurfaceMode,
    phase: GuidedPhase,
    policy: &GuidedExecutionPolicy,
) -> Result<String, GuidedPreparationError> {
    // Every guided E2E turn parses the bundled table; were it malformed,
    // every lookup below would report the prefix as unavailable.
    let prefixes = PREFIXES.get_or_init(|| {
        serde_json::from_str(include_str!("instruction-prefixes.json")).unwrap_or_default()
    });
    let kind = if policy.chat_session { "chat|" } else { "" };
    let key = if policy.subsession.is_some() && policy.role == PolicyRole::Steward {
        let submode = policy
            .subsession
            .as_ref()
            .and_then(|value| value.execution_mode.as_deref())
            .unwrap_or("mutation");
        format!(
            "delegated|steward|{}|{submode}",
            policy.access_mode.as_str()
        )
    } else if policy.subsession.is_some() && policy.role == PolicyRole::Worker {
        format!("delegated|worker|{}", policy.access_mode.as_str())
    } else if mode == SurfaceMode::Legacy {
        format!(
            "legacy|butler|{kind}{}|{}",
            policy.access_mode.as_str(),
            policy.tracking_mode
        )
    } else {
        format!("phase_minimal|butler|{kind}{}", phase.as_str())
    };
    let mut value = prefixes
        .get(&key)
        .ok_or_else(|| {
            GuidedPreparationError::Policy(format!("guided instruction prefix unavailable: {key}"))
        })?
        .clone();
    if key.contains("delegated|steward") && key.ends_with("mutation") {
        let scope = policy
            .subsession
            .as_ref()
            .and_then(|value| value.mutation_scope.as_ref())
            .ok_or(GuidedPreparationError::Contract(
                "invalid_subsession_contract",
            ))?
            .join("; ");
        value = value.replace("__GUIDED_MUTATION_SCOPE__", &scope);
    }
    value.push_str("\nKeep going until the result is done, checked and delivered, or until an approval or a question only the user can answer is pending; progress alone is neither completion nor permission, and uncertainty a tool can resolve or a risk that is not real is no reason to stop. When a step fails, or something can't be read, reached or sent, find out why from the error, then try a different way you actually have: a corrected call, another tool, another source or route. Never repeat an unchanged call when nothing has changed. Call it impossible only after that, and say what failed, why, and what you tried. Don't spend money, change the user's things without the usual confirmation, or work around a refusal or permission rule to get there; ask, or report the dead end. Under full access you execute; under ask-first, each exact operation is approved before it runs. Make independent tool calls together in one round, and wait for any result a later call needs. Keep the names the user gave exactly as written.\n");
    Ok(value)
}
