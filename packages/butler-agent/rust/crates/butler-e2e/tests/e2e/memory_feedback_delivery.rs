//! Delivered lessons in model-visible chat and Steward requests.
#![allow(clippy::unwrap_used, reason = "E2E assertions")]

use std::fs;

use butler_e2e::e2e::{HarnessError, cassette::Cassette, matching, scenario::Setup};
use serde_json::{Value, json};

use crate::delegate_followup::{
    project::{project_session, wait_project_result},
    stub,
};
use crate::memory_feedback::{feedback, json as read_json};
use crate::memory_patterns::setup;

#[tokio::test]
async fn delivered_lesson_reaches_the_main_chat_and_held_ones_do_not() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("FEEDBACK-DELIVERY").await?;
    let delivered = "Use an amber heading for the summary.";
    let held = "Use a violet heading for the summary.";
    let candidate = "Use a silver heading for the summary.";
    let plain = "Use a teal heading for the summary.";
    let date = "2026-10-25";
    let items = [
        ("delivered", "active", Some("delivered"), delivered),
        ("held", "active", Some("held"), held),
        ("candidate", "candidate", None, candidate),
        ("plain", "active", Some("none"), plain),
    ]
    .map(|(id, state, arm, action)| {
        json!({
            "id": id, "scope": "general", "branch": "failure",
            "when": "When writing a summary", "do": action, "example": "",
            "state": state, "arm": arm, "from_now_on": false, "situations": 2,
            "created": date, "updated": date, "last_supported": date,
        })
    });
    let lessons = feedback(&s).join("lessons");
    fs::create_dir_all(&lessons)?;
    fs::write(
        lessons.join("general.json"),
        serde_json::to_vec(&json!({"scope":"general", "items":items}))?,
    )?;

    let message = "Summarize the notes.";
    let (_, turn) = s.turn("general", message).await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    let requests = s.provider()?.requests();
    let text = requests
        .iter()
        .find(|body| {
            matching::key("/v1/responses", body, &Default::default()).user_request == message
        })
        .unwrap()
        .to_string();
    let title = "What I learned from past work";
    assert!(text.contains(title));
    assert!(text.contains(delivered));
    assert!(text.contains(plain));
    assert!(!text.contains(held));
    assert!(!text.contains(candidate));

    let config = s.sandbox.data.join("butler.config.json");
    let mut value = if config.exists() {
        read_json(&config)
    } else {
        Value::Null
    };
    value["cognition"]["feedbackLoop"]["enabled"] = json!(false);
    fs::write(config, serde_json::to_vec(&value)?)?;

    let message = "Summarize the remaining notes.";
    let (_, turn) = s.turn("general", message).await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    let text = s
        .provider()?
        .requests_since(requests.len())
        .iter()
        .find(|body| {
            matching::key("/v1/responses", body, &Default::default()).user_request == message
        })
        .unwrap()
        .to_string();
    assert!(!text.contains(title));
    assert!(!text.contains(delivered));
    s.finish().await
}

#[tokio::test]
async fn project_lesson_reaches_the_steward_of_that_project() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start(false).await?;
    let s = Setup::new("PROJECT-FEEDBACK-DELIVERY")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .start()
        .await?;
    let (project_id, parent) = project_session(&s).await?;
    let marker = "Include the source's revision date in the findings.";
    let date = "2026-10-25";
    let lessons = feedback(&s).join("lessons");
    fs::create_dir_all(&lessons)?;
    fs::write(
        lessons.join(format!("{project_id}.json")),
        serde_json::to_vec(&json!({
            "scope": project_id,
            "items": [{
                "id": "delivered", "scope": project_id, "branch": "failure",
                "when": "When checking sources", "do": marker, "example": "",
                "state": "active", "arm": "delivered", "from_now_on": false, "situations": 2,
                "created": date, "updated": date, "last_supported": date,
            }],
        }))?,
    )?;

    s.turn(&parent, stub::OWNER).await?;
    wait_project_result(&s, &parent, None).await?;
    assert!(script.requests.lock().unwrap().iter().any(|body| {
        let key = matching::key("/v1/responses", body, &Default::default());
        let text = body.to_string();
        key.user_request.starts_with("role: steward")
            && text.contains("What I learned in this project")
            && text.contains(marker)
    }));
    s.finish().await?;
    server.abort();
    Ok(())
}
