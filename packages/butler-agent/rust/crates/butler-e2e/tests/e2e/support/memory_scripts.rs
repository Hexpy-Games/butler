//! Script responses and terminal events for memory scenarios.
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "E2E helpers shared by several test binaries; test assertions"
)]

use butler_e2e::e2e::{
    HarnessError, cassette::ResponseRecord, provider::title_response, scenario::Scenario,
};
use serde_json::{Value, json};
use std::time::Duration;

pub(crate) fn task(request: &Value) -> Value {
    let text = request["input"]
        .as_str()
        .or_else(|| request["input"][0]["content"][0]["text"].as_str())
        .unwrap_or("");
    serde_json::from_str(text).unwrap_or(Value::Null)
}
pub(crate) fn update(id: &Value, ids: &[Value]) -> Value {
    json!({"pattern_id":id,"title":"Morning research","intent":"Prepare a morning report",
        "window":{"days":["mon","tue","wed","thu","fri"],"start":"07:30","end":"08:30"},"evidence_ids":ids})
}
pub(crate) fn candidate(id: &Value) -> Value {
    json!({"pattern_id":id,"kind":"schedule","lens":"productivity","topic":"Morning report","message":"I noticed you look for a morning report. Want me to prepare it?","title":"Prepare your morning report", "action":{"title":"Morning report",
        "prompt":"Research and summarize the latest information.","schedule":{"type":"weekdays","time":"07:25"}}})
}
pub(crate) fn review(request: &Value) -> Option<ResponseRecord> {
    let t = task(request);
    if !t["task"].as_str()?.ends_with("_review") {
        return None;
    }
    let reviews: Vec<_> = t["candidates"]
        .as_array()?
        .iter()
        .map(|c| json!({"id":c["id"],"keep":true,"reason":"Useful."}))
        .collect();
    Some(title_response(&json!({"reviews":reviews}).to_string()))
}
pub(crate) fn responder(request: &Value) -> Option<ResponseRecord> {
    let task = task(request);
    if let Some(reply) = review(request) {
        return Some(reply);
    }
    let content = match task["task"].as_str() {
        Some("pattern_extraction") => {
            let ids: Vec<_> = task["events"]
                .as_array()?
                .iter()
                .map(|e| e["id"].clone())
                .collect();
            let removed = task["removed"][0]["id"].clone();
            let existing = task["patterns"][0]["id"].clone();
            let first = if removed.is_null() { existing } else { removed };
            let (a, b): (Vec<_>, Vec<_>) =
                ids.into_iter().enumerate().partition(|(i, _)| i % 2 == 0);
            json!({"updates":[update(&first, &a.into_iter().map(|(_, id)|id).collect::<Vec<_>>()),
                update(&Value::Null, &b.into_iter().map(|(_, id)|id).collect::<Vec<_>>())]})
        }
        Some("pattern_proposal") => {
            let ids: Vec<_> = if task["removed"][0]["id"].is_string() {
                vec![task["removed"][0]["id"].clone()]
            } else {
                task["patterns"]
                    .as_array()?
                    .iter()
                    .map(|p| p["id"].clone())
                    .collect()
            };
            json!({"candidates":ids.iter().map(candidate).collect::<Vec<_>>()})
        }
        _ => {
            return briefing(request).or_else(|| Some(title_response(r#"{"candidates":[]}"#)));
        }
    };
    Some(title_response(&format!("```json\n{content}\n```")))
}

pub(crate) fn briefing_task(request: &Value) -> bool {
    let raw = request["input"]
        .as_str()
        .or_else(|| request["input"][0]["content"][0]["text"].as_str())
        .unwrap_or("");
    serde_json::from_str::<Value>(raw).is_ok_and(|task| {
        matches!(
            task["task"].as_str(),
            Some("general_new_chat_briefing" | "project_new_chat_briefing")
        )
    })
}

pub(crate) fn briefing(request: &Value) -> Option<ResponseRecord> {
    if let Some(reply) = review(request) {
        return Some(reply);
    }
    if !briefing_task(request) {
        return None;
    }
    let content = json!({"moment":"Today","title":"Welcome","description":"Topics to discuss",
        "suggestions":(0..4).map(|n|json!({"id":format!("topic-{n}"),"title":format!("Topic {n}"),
            "description":"Explore","text":"Discuss this topic","source_kind":"current_interest"}))
            .collect::<Vec<_>>(),
        "title_variants":{"morning":"Welcome","afternoon":"Welcome","evening":"Welcome","night":"Welcome"}});
    Some(title_response(&content.to_string()))
}

pub(crate) async fn terminal(
    s: &Scenario,
    trigger: &str,
    phase: &str,
) -> Result<Value, HarnessError> {
    tokio::time::timeout(Duration::from_secs(90), async {
        loop {
            let events = s.gw.events_since(0).await?;
            let matching: Vec<_> = events
                .iter()
                .filter(|e| {
                    e["type"] == "memory.operation"
                        && e["payload"]["kind"] == "consolidation"
                        && e["payload"]["trigger"] == trigger
                })
                .collect();
            if let Some(done) = matching.iter().find(|e| e["payload"]["phase"] == phase) {
                let id = &done["payload"]["operation_id"];
                let running = matching
                    .iter()
                    .find(|e| {
                        e["payload"]["operation_id"] == *id && e["payload"]["phase"] == "running"
                    })
                    .expect("running event precedes completion");
                assert_eq!(running["payload"]["sequence"], 1);
                assert_eq!(done["payload"]["sequence"], 2);
                return Ok(done["payload"].clone());
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("consolidation terminal event")
}
pub(crate) fn successful_profile(request: &Value) -> Option<ResponseRecord> {
    if task(request)["task"] == "pattern_extraction" {
        return Some(butler_e2e::e2e::provider::title_response(
            r#"{"updates":[]}"#,
        ));
    }
    briefing(request).or_else(|| {
        Some(butler_e2e::e2e::provider::title_response(
            r#"{"candidates":[]}"#,
        ))
    })
}
