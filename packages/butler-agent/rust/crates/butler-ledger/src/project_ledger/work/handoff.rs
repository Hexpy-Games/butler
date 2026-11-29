//! Moving a handoff binding preserves earlier Work and its delegated owner.
use super::codec::Snapshot;
use serde_json::Value;

pub(super) fn next_binding_revision(prior: Option<&Snapshot>, turn: &str) -> u64 {
    prior
        .and_then(|prior| prior.manifest.get("bindingRefs").and_then(Value::as_array))
        .into_iter()
        .flatten()
        .filter(|item| item.get("turnId").and_then(Value::as_str) == Some(turn))
        .filter_map(|item| item.get("revision").and_then(Value::as_u64))
        .max()
        .unwrap_or(0)
        + 1
}
