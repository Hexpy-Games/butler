//! The reasoning text an OpenAI-compatible chat answer carries beside its
//! answer: a reasoning field, or a `<think>` block that opens the content.
use serde_json::Value;

pub(super) const THINK_OPEN: &str = "<think>";
pub(super) const THINK_CLOSE: &str = "</think>";

/// The reasoning text of a chat delta or message: the first non-empty of
/// `reasoning_content` and `reasoning`, else the text and summary items of
/// `reasoning_details` in order (encrypted items are not text).
pub(super) fn chat_reasoning(value: &Value) -> Option<String> {
    let field = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
    };
    if let Some(text) = field("reasoning_content").or_else(|| field("reasoning")) {
        return Some(text.to_owned());
    }
    let details: String = value
        .get("reasoning_details")?
        .as_array()?
        .iter()
        .filter_map(|item| match item["type"].as_str() {
            Some("reasoning.text") => item["text"].as_str(),
            Some("reasoning.summary") => item["summary"].as_str(),
            _ => None,
        })
        .collect();
    (!details.is_empty()).then_some(details)
}

/// A `<think>` block that opens `content` (after whitespace): its reasoning
/// and the answer after it. An unterminated block is all reasoning.
pub(super) fn leading_think(content: &str) -> Option<(&str, &str)> {
    let rest = content.trim_start().strip_prefix(THINK_OPEN)?;
    Some(rest.split_once(THINK_CLOSE).unwrap_or((rest, "")))
}
