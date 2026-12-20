//! #2788 — Reasoning a custom (OpenAI-compatible) model returns is the
//! user's to see: a `reasoning_content` stream and a `<think>` block that
//! opens the content both show on the thinking line, never as answer text,
//! and the opt-in durable thinking body keeps the whole text.
#![allow(clippy::unwrap_used, reason = "E2E assertions")]

use butler_e2e::e2e::HarnessError;
use butler_e2e::e2e::events::LiveEvents;
use butler_e2e::e2e::fake_servers::{ChatBehavior, FakeServer};
use butler_e2e::e2e::gateway::turn_state;
use serde_json::{Value, json};

use crate::setup_local_models_support::{use_local_model, with_local_server};

/// What one turn showed: live `turn.thinking` payloads, the streamed answer
/// texts, the delivered answer, and the durable round's title and body.
struct Shown {
    thinking: Vec<Value>,
    streamed: Vec<String>,
    answer: String,
    title: String,
    body: String,
}

async fn reasoning_turn(
    id: &str,
    reasoning: Option<&str>,
    answer: &str,
) -> Result<Shown, HarnessError> {
    let server = FakeServer::local_models(ChatBehavior {
        chunk_delay: std::time::Duration::from_millis(150),
        reasoning: reasoning.map(str::to_owned),
        answer: answer.into(),
        ..ChatBehavior::default()
    })
    .await?;
    let s = with_local_server(id, &server).await?;
    use_local_model(&s, &server.base_url).await?;
    let saved =
        s.gw.patch("/settings", json!({"show_thinking": true}))
            .await?;
    assert_eq!(saved.status, 200, "{}", saved.text);
    let live = LiveEvents::subscribe(&s.gw, 0).await?;
    let (turn_id, turn) = s.turn("general", "Answer briefly.").await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    let events = live.snapshot();
    let thinking = events
        .iter()
        .filter(|e| e["type"] == "turn.thinking")
        .map(|e| e["payload"].clone())
        .collect();
    let streamed = events
        .iter()
        .map(|e| &e["payload"]["message"])
        .filter(|m| m["turn_id"] == turn_id.as_str() && m["status"] == "streaming")
        .map(|m| m["text"].as_str().unwrap_or_default().to_owned())
        .collect();
    let messages = s.gw.messages("general").await?;
    let delivered = messages
        .iter()
        .find(|m| m["role"] == "assistant" && m["turn_id"] == turn_id.as_str())
        .unwrap();
    let rows: Vec<_> = messages
        .iter()
        .flat_map(|m| m["turn_activity_rows"].as_array().into_iter().flatten())
        .filter(|r| r["thinking_title"].is_string())
        .collect();
    assert_eq!(rows.len(), 1, "one thinking round: {messages:?}");
    let output =
        s.gw.get(&format!(
            "/turns/{turn_id}/operations/{}/output?result_id={}&offset=0",
            rows[0]["tool_call_id"].as_str().unwrap(),
            rows[0]["tool_result_id"].as_str().unwrap()
        ))
        .await?;
    assert_eq!(output.status, 200, "{}", output.text);
    let shown = Shown {
        thinking,
        streamed,
        answer: delivered["text"].as_str().unwrap_or_default().to_owned(),
        title: rows[0]["thinking_title"].as_str().unwrap().to_owned(),
        body: output.data()["content"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
    };
    drop(live);
    s.finish().await?;
    Ok(shown)
}

#[tokio::test]
async fn custom_endpoint_reasoning_content_shows_as_thinking() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let shown = reasoning_turn(
        "RAW-REASONING-FIELD",
        Some("**Checking the request**\nLooking at what was asked."),
        "Done here.",
    )
    .await?;
    assert!(
        shown
            .thinking
            .iter()
            .any(|p| p["line"] == "Checking the request"),
        "{:?}",
        shown.thinking
    );
    assert_eq!(shown.answer, "Done here.");
    assert!(
        !shown.streamed.is_empty() && shown.streamed.iter().all(|text| !text.contains("Looking")),
        "{:?}",
        shown.streamed
    );
    assert_eq!(shown.title, "Checking the request");
    assert!(
        shown.body.contains("Looking at what was asked."),
        "{}",
        shown.body
    );
    Ok(())
}

#[tokio::test]
async fn think_tag_stream_shows_as_thinking() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let shown = reasoning_turn(
        "RAW-REASONING-THINK-TAG",
        None,
        "<think>Weighing two options.</think>Pick A.",
    )
    .await?;
    assert!(
        shown.thinking.iter().any(|p| p["summary"]
            .as_str()
            .is_some_and(|s| s.contains("Weighing"))),
        "{:?}",
        shown.thinking
    );
    assert_eq!(shown.answer, "Pick A.");
    assert!(
        !shown.streamed.is_empty()
            && shown
                .streamed
                .iter()
                .all(|text| !text.contains("<think") && !text.contains("Weighing")),
        "{:?}",
        shown.streamed
    );
    assert!(
        shown.body.contains("Weighing two options."),
        "{}",
        shown.body
    );
    Ok(())
}
