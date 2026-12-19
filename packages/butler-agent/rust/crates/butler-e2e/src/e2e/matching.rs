//! Match-key extraction from provider request bodies (Responses API and Chat
//! Completions shapes).

use serde_json::Value;

use super::cassette::MatchKey;
use super::sanitize::Placeholders;

/// The turn prompt as the product rendered it: a string input, or the
/// concatenated text of the leading user items (the prompt may span several).
pub fn turn_prompt(body: &Value) -> String {
    let input = &body["input"];
    if let Some(text) = input.as_str() {
        return text.to_owned();
    }
    input
        .as_array()
        .into_iter()
        .flatten()
        .take_while(|item| item["role"] == "user")
        .filter_map(|item| item["content"][0]["text"].as_str())
        .collect()
}

pub fn key(path: &str, body: &Value, placeholders: &Placeholders) -> MatchKey {
    let effort = body["reasoning"]["effort"]
        .as_str()
        .or_else(|| body["reasoning_effort"].as_str())
        .map(str::to_owned);
    let items = body["input"]
        .as_array()
        .or_else(|| body["messages"].as_array())
        .cloned()
        .unwrap_or_default();
    // The request is the last user item carrying a structural request heading;
    // later user-role items are product context updates (e.g. "Updated
    // current Work context"), which embed ids and tool arguments.
    let last_user = items
        .iter()
        .rposition(|item| item["role"] == "user" && request_start(&text_of(item)).is_some())
        .or_else(|| items.iter().rposition(|item| item["role"] == "user"));
    let user_request = last_user
        .map(|index| user_request(&text_of(&items[index]), placeholders))
        .unwrap_or_default();
    let round = last_user
        .map(|index| items[index + 1..].iter().filter_map(item_kind).collect())
        .unwrap_or_default();
    MatchKey {
        path: path.to_owned(),
        model: body["model"].as_str().unwrap_or_default().to_owned(),
        effort,
        user_request,
        round,
    }
}

fn text_of(item: &Value) -> String {
    match &item["content"] {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// Extract the final request block, accepting the legacy cassette layout.
pub fn user_request(text: &str, placeholders: &Placeholders) -> String {
    let start = request_start(text).unwrap_or(0);
    let rest = &text[start..];
    let end = rest.find("Current scope:").unwrap_or(rest.len());
    let span = normalize_volatile(&placeholders.hide(&rest[..end]));
    span.split_whitespace().collect::<Vec<_>>().join(" ")
}

const REQUEST_HEADINGS: [&str; 4] = [
    "## Current request\n",
    "## Delegated result\nfrom: delegated task\n",
    "## Delegated result\nfrom: background worker\n",
    "User request:",
];

pub fn request_start(text: &str) -> Option<usize> {
    REQUEST_HEADINGS
        .iter()
        .filter_map(|heading| text.rfind(heading).map(|index| index + heading.len()))
        .max()
}

/// Values the product writes into background prompts that differ on every
/// run (clock readings, consolidation run ids, the local time of day, record
/// digests and uuids) are named, so a recording matches the same request
/// made at another time. Idempotent; also applied to recorded keys on load.
pub fn normalize_volatile(text: &str) -> String {
    static PATTERNS: std::sync::OnceLock<Vec<(regex::Regex, &'static str)>> =
        std::sync::OnceLock::new();
    let patterns = PATTERNS.get_or_init(|| {
        [
            (
                r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:?\d{2})",
                "{{TIME}}",
            ),
            (
                r"\bcr_(?:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}|scheduled_(?:[0-9a-f]{32}|[0-9]{14}(?:_[0-9a-f]{32})?))\b",
                "{{RUN_ID}}",
            ),
            (
                r#""time_of_day":\s*"(?:morning|afternoon|evening|night)""#,
                r#""time_of_day": "{{TIME_OF_DAY}}""#,
            ),
            // Content digests and uuids of per-run records (revisions,
            // session and message ids) that a briefing lists as sources.
            (r"\b[0-9a-f]{64}\b", "{{DIGEST}}"),
            (
                r"\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b",
                "{{UUID}}",
            ),
        ]
        .into_iter()
        .filter_map(|(pattern, name)| regex::Regex::new(pattern).ok().map(|regex| (regex, name)))
        .collect()
    });
    let mut out = text.to_owned();
    for (regex, name) in patterns {
        out = regex.replace_all(&out, *name).into_owned();
    }
    out
}

fn item_kind(item: &Value) -> Option<String> {
    let kind = match (item["role"].as_str(), item["tool_calls"].is_array()) {
        (Some("assistant"), true) => "function_call".to_owned(),
        (Some("assistant"), false) => "message".to_owned(),
        (Some("tool"), _) => "function_call_output".to_owned(),
        (Some(role), _) => role.to_owned(),
        (None, _) => item["type"].as_str()?.to_owned(),
    };
    (kind != "reasoning").then_some(kind)
}
