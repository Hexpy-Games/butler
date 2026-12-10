//! Weekly announcements from nightly feedback.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "E2E assertions")]

use std::time::Duration;

use butler_e2e::e2e::HarnessError;
use serde_json::json;

use crate::memory_feedback::{
    feedback, json as read_json, lines, seed_work, stage1_reply, stage2_reply,
};
use crate::memory_patterns::{run, setup};
use crate::memory_scripts::task;

#[tokio::test]
async fn night_that_activates_a_lesson_announces_it_once() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("FEEDBACK-DIGEST").await?;
    s.patch_settings(
        json!({"timezone":"UTC","quiet_hours_start":"01:00","quiet_hours_end":"02:00"}),
        "digest delivery",
    )
    .await?;
    s.provider()?.set_chat_responder(|request| {
        if task(request)["task"] == "feedback_lessons" {
            stage2_reply(request)
        } else {
            stage1_reply(request)
        }
    });
    seed_work(&s)?;
    run(&s).await?;

    let message = tokio::time::timeout(Duration::from_secs(90), async {
        loop {
            if let Some(message) =
                s.gw.messages("general")
                    .await?
                    .into_iter()
                    .find(|m| m["initiated"]["kind"] == "lessons_digest")
            {
                return Ok::<_, HarnessError>(message);
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("weekly lessons announcement")?;
    let root = feedback(&s);
    let lessons = read_json(&root.join("lessons/general.json"));
    let lesson = &lessons["items"][0];
    assert_eq!(lesson["state"], "active");
    assert!(
        message["text"]
            .as_str()
            .unwrap()
            .contains(lesson["do"].as_str().unwrap())
    );
    assert!(lesson["announced"].is_string());
    let events = lines(&root.join("events/2026-10.jsonl"));
    assert_eq!(
        events
            .iter()
            .filter(|event| event["type"] == "announced" && event["lesson"] == lesson["id"])
            .count(),
        1
    );

    run(&s).await?;
    assert_eq!(
        s.gw.messages("general")
            .await?
            .iter()
            .filter(|m| m["initiated"]["kind"] == "lessons_digest")
            .count(),
        1
    );
    s.finish().await
}
