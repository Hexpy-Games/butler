use serde_json::{Value, json};

pub(super) struct Fields<'a> {
    pub(super) kind: &'a str,
    pub(super) topic: Option<&'a str>,
    pub(super) route: Value,
    pub(super) brief: Option<(&'a str, &'a str)>,
    pub(super) prompt: &'a str,
}

pub(super) fn fields(candidate: &Value) -> Fields<'_> {
    let brief = &candidate["action"]["research_brief"];
    Fields {
        kind: candidate["action"]["kind"].as_str().unwrap_or_default(),
        topic: candidate["topic"].as_str(),
        route: candidate
            .get("route")
            .cloned()
            .unwrap_or_else(|| json!({"to":"here"})),
        brief: brief["brief"].as_str().zip(brief["returns"].as_str()),
        prompt: candidate["message"].as_str().unwrap_or_default(),
    }
}

pub(super) fn panel(bundle: &str, candidates: &[Value]) -> Value {
    let candidates: Vec<_> = candidates
        .iter()
        .map(|candidate| {
            let fields = fields(candidate);
            let mut panel = candidate.clone();
            panel["kind"] = json!(fields.kind);
            panel["topic"] = json!(fields.topic);
            panel["route"] = fields.route;
            if fields.kind != "research" && candidate["state"] == "pending" {
                panel["body"] = json!(fields.prompt);
            }
            panel
        })
        .collect();
    json!({"kind":"pattern_proposal","bundle_id":bundle,"candidates":candidates})
}

pub(super) fn compose_text(panel: &Value, language: &str) -> String {
    panel["candidates"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|candidate| {
            let body = candidate["body"]
                .as_str()
                .filter(|body| !body.trim().is_empty())?;
            Some(
                candidate["conversation"]["title"]
                    .as_str()
                    .map_or_else(|| body.to_owned(), |title| started_line(title, language)),
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

pub(super) fn started_line(title: &str, language: &str) -> String {
    if language.starts_with("ko") {
        format!("‘{title}’에서 대화를 시작했습니다.")
    } else {
        format!("Started in ‘{title}’.")
    }
}

pub(super) fn drop_empty_research(panel: &mut Value) {
    if let Some(candidates) = panel["candidates"].as_array_mut() {
        candidates
            .retain(|candidate| candidate["kind"] != "research" || candidate["body"].is_string());
    }
}

/// Gateway-only fields; applied where a panel leaves the gateway (origin, public_proposals).
pub(super) fn redact(panel: &mut Value) {
    if let Some(candidates) = panel["candidates"].as_array_mut() {
        for candidate in candidates {
            if let Some(action) = candidate["action"].as_object_mut() {
                action.remove("prompt");
                action.remove("research_brief");
            }
        }
    }
}
