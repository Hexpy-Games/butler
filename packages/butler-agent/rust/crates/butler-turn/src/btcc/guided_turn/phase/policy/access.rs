use super::GuidedExecutionPolicy;
use crate::btcc::{
    AccessDecision, AccessMode, AccessRequest, CapabilityKind, TargetScope, TurnRecord, TurnTaint,
};
use serde_json::{Value, json};

/// Project an answered permission revision without retaining revoked tool requirements.
pub fn project_turn_access_mode(turn: &mut TurnRecord, mode: &AccessMode) {
    turn.model_selection
        .controls
        .insert("accessMode".into(), json!(mode));
    let Some(policy) = turn
        .context
        .get_mut("executionPolicy")
        .and_then(Value::as_object_mut)
    else {
        return;
    };
    policy.insert("accessMode".into(), json!(mode));
    for field in ["requiredNativeTools", "required_tools"] {
        if let Some(tools) = policy.get_mut(field).and_then(Value::as_array_mut) {
            tools.retain(|tool| {
                tool.as_str()
                    .is_none_or(|name| GuidedExecutionPolicy::requirement_allowed(mode, name))
            });
        }
    }
    let worker = policy.get("role").and_then(Value::as_str) == Some("worker");
    if worker && *mode != AccessMode::FullAccess {
        policy.insert("requiredNativeToolProfiles".into(), json!([]));
    } else if let Some(profiles) = policy
        .get_mut("requiredNativeToolProfiles")
        .and_then(Value::as_array_mut)
    {
        profiles.retain(|profile| {
            profile
                .as_str()
                .is_none_or(|name| GuidedExecutionPolicy::profile_allowed(mode, worker, name))
        });
    }
}

impl GuidedExecutionPolicy {
    /// The profiles that can still be offered below full access: none to a
    /// worker, else project, and workspace where effects are reviewed. Requiring
    /// another one would end the turn.
    pub(crate) fn profile_allowed(mode: &AccessMode, worker: bool, name: &str) -> bool {
        *mode == AccessMode::FullAccess
            || !worker && (name == "project" || name == "workspace" && mode.reviews_effects())
    }

    pub(crate) fn requirement_allowed(mode: &AccessMode, name: &str) -> bool {
        !matches!(
            crate::btcc::decide(
                mode,
                AccessRequest {
                    kind: CapabilityKind::of_call(name, &serde_json::Map::new(), false),
                    scope: TargetScope::NoTarget,
                    taint: TurnTaint::Clean,
                }
            ),
            AccessDecision::Deny(_)
        )
    }
}
