//! The background model contracts, each answered from its own input, so that a
//! stored reply carries the marker words it was given.
use super::super::script;
use crate::memory_scripts::{candidate, review, task, update};
use butler_e2e::e2e::{cassette::ResponseRecord, provider::title_response};
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// The chats' marker words (32 hex digits) that `value` quotes.
fn quoted(value: &Value) -> String {
    let text = value.to_string();
    let words: BTreeSet<&str> = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| word.len() == 32 && word.bytes().all(|b| b.is_ascii_hexdigit()))
        .collect();
    words.into_iter().collect::<Vec<_>>().join(" ")
}

fn each<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value[key].as_array().into_iter().flatten()
}

/// Background contracts, each answered from its own input.
pub(super) fn background(request: &Value) -> Option<ResponseRecord> {
    if let Some(reply) = review(request) {
        return Some(reply);
    }
    let input = task(request);
    let words = quoted(&request["input"]);
    let reply = match input["task"].as_str() {
        Some("extract_profile_candidates") => json!({"candidates": each(&input, "observations")
            .map(|seen| json!({"category":"communication","summary":quoted(seen),
                "source_type":"explicit","confidence":"high","evidence_refs":[seen["ref"]],
                "sensitive_domain":false}))
            .collect::<Vec<_>>()}),
        Some("pattern_extraction") => {
            let ids: Vec<Value> = each(&input, "events").map(|e| e["id"].clone()).collect();
            let mut pattern = update(&input["patterns"][0]["id"], &ids);
            pattern["intent"] = json!(words);
            json!({"updates":[pattern]})
        }
        Some("pattern_proposal") => json!({"candidates": each(&input, "patterns")
            .map(|pattern| {
                let mut card = candidate(&pattern["id"]);
                card["message"] = json!(quoted(pattern));
                card
            })
            .collect::<Vec<_>>()}),
        Some("general_new_chat_briefing" | "project_new_chat_briefing") => json!({
            "moment":"Today","title":"Welcome","description":words,
            "suggestions":(0..4).map(|n| json!({"id":format!("topic-{n}"),
                "title":format!("Topic {n}"),"description":words,"text":words,
                "source_kind":"current_interest"})).collect::<Vec<_>>(),
            "title_variants":{"morning":"Welcome","afternoon":"Welcome",
                "evening":"Welcome","night":"Welcome"}}),
        Some("feedback_work_records") => json!({"records": each(&input, "records")
            .map(|record| json!({"bundle":record["bundle"],"asked":quoted(record),
                "how":"Answered","next_is_correction":false,
                "failures":[{"did":quoted(record),"needed":quoted(record),
                    "tool_or_delivery":false,"from_now_on":false,"evidence":"M",
                    "call_id":null,"message_id":null}]}))
            .collect::<Vec<_>>()}),
        Some("feedback_lessons") => json!({"edits":[{"op":"add","when":words,"do":words,
            "example":words,"from_now_on":false,
            "ids": each(&input, "failures").map(|f| f["id"].clone()).collect::<Vec<_>>()}]}),
        _ => {
            let instructions = request["instructions"].as_str().unwrap_or_default();
            return if instructions.starts_with("You keep a short") {
                Some(title_response(&format!("- {words}")))
            } else {
                script::chat(request)
            };
        }
    };
    Some(title_response(&reply.to_string()))
}
