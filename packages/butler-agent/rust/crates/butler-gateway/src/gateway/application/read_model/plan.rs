//! What a stored `plan_json` shows on its message.

use serde_json::{Value, json};

use crate::gateway::PlanProposal;

/// An old plan card or a proposal; anything else shows neither.
pub(super) fn project(stored: Option<&str>) -> (Option<Value>, Option<PlanProposal>) {
    let Some(stored) = stored.and_then(|text| serde_json::from_str::<Value>(text).ok()) else {
        return (None, None);
    };
    match stored["kind"].as_str() {
        Some("plan") => (document(&stored), None),
        Some("proposal") => {
            let proposal = serde_json::from_value::<PlanProposal>(stored).ok();
            (
                None,
                proposal.filter(|value| !value.title.trim().is_empty()),
            )
        }
        _ => (None, None),
    }
}

/// Stored cards name their text `body`; the App reads `markdown`.
fn document(stored: &Value) -> Option<Value> {
    let markdown = stored.get("body").or_else(|| stored.get("markdown"))?;
    Some(json!({
        "id": stored.get("id")?.as_str()?,
        "title": stored.get("title")?.as_str()?,
        "status": stored.get("status")?.as_str()?,
        "markdown": markdown.as_str()?,
    }))
}
