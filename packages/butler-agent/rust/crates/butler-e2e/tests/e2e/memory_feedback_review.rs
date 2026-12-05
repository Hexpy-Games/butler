//! Owner review of delivered lessons and feedback export.
#![allow(clippy::unwrap_used, reason = "E2E assertions")]

use std::fs;

use butler_e2e::e2e::{HarnessError, matching};
use serde_json::{Value, json};

use crate::{
    memory_feedback::{feedback, json as read_json, lines, seed_work},
    memory_patterns::setup,
};

#[tokio::test]
async fn owner_turns_a_lesson_off_edits_it_and_exports() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("FEEDBACK-REVIEW").await?;
    let root = feedback(&s);
    let id = "l-000000000001";
    let marker_a = "Use an amber heading for the summary.";
    let marker_b = "Use a green heading for the summary.";
    let date = "2026-10-25";
    let lesson_path = root.join("lessons/general.json");
    fs::create_dir_all(root.join("lessons"))?;
    fs::write(
        &lesson_path,
        serde_json::to_vec(&json!({
            "scope": "general",
            "items": [{
                "id": id, "scope": "general", "branch": "failure",
                "when": "When summarizing notes", "do": marker_a, "example": "",
                "state": "active", "arm": "delivered", "from_now_on": false,
                "situations": 2, "created": date, "updated": date, "last_supported": date,
            }],
        }))?,
    )?;
    seed_work(&s)?;
    let work_path = root.join("work/general/2026-10.jsonl");
    let work = lines(&work_path);
    fs::write(&work_path, format!("{}\n", work[0]))?;

    let list = s.gw.get("/memory/lessons").await?;
    assert_eq!(list.status, 200, "{}", list.text);
    let rows = list.data()["items"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["on"], true);
    assert_eq!(rows[0]["do"], marker_a);

    let path = format!("/memory/lessons/{id}");
    let retire = json!({"scope": "general", "op": "retire"});
    assert_eq!(s.gw.post(&path, retire.clone()).await?.status, 200);
    let message = "Summarize the notes.";
    let (_, turn) = s.turn("general", message).await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    let text = request_text(&s.provider()?.requests(), message);
    assert!(!text.contains("What I learned from past work"));
    assert!(!text.contains(marker_a));
    assert_eq!(
        s.gw.get("/memory/lessons").await?.data()["items"][0]["on"],
        false
    );

    let restore = json!({"scope": "general", "op": "restore"});
    assert_eq!(s.gw.post(&path, restore).await?.status, 200);
    let edit = json!({
        "scope": "general", "op": "edit", "when": "When writing a summary", "do": marker_b,
    });
    assert_eq!(s.gw.post(&path, edit).await?.status, 200);
    let message = "Summarize the remaining notes.";
    let (_, turn) = s.turn("general", message).await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    let text = request_text(&s.provider()?.requests(), message);
    assert!(text.contains(marker_b));
    assert!(!text.contains(marker_a));

    assert_eq!(s.gw.post(&path, retire.clone()).await?.status, 200);
    assert_eq!(s.gw.post(&path, retire).await?.status, 409);

    let events = lines(&root.join("events/2026-10.jsonl"));
    let export = s.gw.get("/memory/lessons/export").await?;
    assert_eq!(export.status, 200, "{}", export.text);
    let data = export.data();
    for kind in ["retired", "restored", "edited"] {
        let event = events
            .iter()
            .find(|event| {
                event["lesson"] == id && event["type"] == kind && event["actor"] == "owner"
            })
            .unwrap();
        assert!(data["events"].as_array().unwrap().contains(event));
    }
    assert_eq!(
        data["lessons"][0]["items"][0]["id"],
        read_json(&lesson_path)["items"][0]["id"]
    );
    assert_eq!(data["work"]["general"][0]["id"], work[0]["id"]);
    s.finish().await
}

fn request_text(requests: &[Value], message: &str) -> String {
    requests
        .iter()
        .find(|body| {
            matching::key("/v1/responses", body, &Default::default()).user_request == message
        })
        .unwrap()
        .to_string()
}
