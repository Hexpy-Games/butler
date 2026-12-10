//! Inspect pending questions, answer them, and check attention.
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "E2E helpers shared by several test binaries; test assertions"
)]

use butler_e2e::e2e::{HarnessError, gateway::turn_state, scenario::Scenario};
use serde_json::Value;
use std::time::Duration;

pub(crate) async fn pending(
    s: &Scenario,
    turn: &str,
    questions: Value,
) -> Result<Value, HarnessError> {
    let parked =
        s.gw.wait_turn(
            "general",
            turn,
            &["waiting_for_form", "failed", "delivered"],
            Duration::from_secs(20),
        )
        .await?;
    assert_eq!(turn_state(&parked), "waiting_for_form", "{parked}");
    let view = s.gw.get("/session-view?session_id=general").await?;
    assert_eq!(view.status, 200, "{}", view.text);
    let question = view.data()["pending_questions"][0].clone();
    assert_eq!(question["questions"], questions);
    assert_attention(s, true).await?;
    Ok(question)
}
pub(crate) async fn reply(s: &Scenario, q: &Value, response: Value) -> Result<Value, HarnessError> {
    let response =
        s.gw.post(
            &format!(
                "/authority-requests/{}/answer?session_id=general",
                q["request_ref"].as_str().unwrap()
            ),
            response,
        )
        .await?;
    assert_eq!(response.status, 202, "{}", response.text);
    Ok(response.data().clone())
}
pub(crate) async fn assert_attention(s: &Scenario, expected: bool) -> Result<(), HarnessError> {
    let nav = s.gw.get("/navigation").await?;
    assert_eq!(nav.status, 200);
    let general = nav.data()["chats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == "general")
        .unwrap();
    assert_eq!(general["attention_required"], expected, "{general}");
    Ok(())
}
