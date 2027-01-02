//! ED-01 to ED-10: live external replies use the turn stream and timeline.
#![allow(clippy::unwrap_used, reason = "E2E assertions")]

use std::{path::PathBuf, time::Duration};

use butler_e2e::e2e::{
    HarnessError,
    events::{LiveEvents, event_turn_id, turn_event_kind},
    scenario::Access,
};
use serde_json::{Value, json};

use crate::external_work::{
    both,
    support::{Cli, External, setup, start},
    waiting::chat_waits_after_delegating,
};

const WAIT: Duration = Duration::from_secs(30);

async fn start_held(cli: Cli, name: &str) -> Result<(External, PathBuf), HarnessError> {
    let setup = setup(cli, name, Access::FullAccess)?;
    std::fs::write(
        setup.sandbox.chat_folder("general")?.join("seed.txt"),
        "Seed",
    )?;
    let release = setup.sandbox.home.join("release");
    let run = start(
        cli,
        setup,
        json!([[
            {"stream":{"thinking":["**Checking the file**\n"],"text":["I will look. "],"calls":[
                {"name":"read_file","arguments":{"requests":[{"path":"seed.txt"}]}}
            ],"then":{"text":["I will check again. "],"calls":[
                {"name":"read_file","arguments":{"requests":[{"path":"seed.txt"}]}}
            ]}}},
            {"stream":{"text":["The ","answer."],"hold":release}}
        ]]),
    )
    .await?;
    Ok((run, release))
}

async fn show_thinking(run: &External) -> Result<(), HarnessError> {
    let settings = run
        .s
        .gw
        .patch("/settings", json!({"show_thinking":true}))
        .await?;
    assert_eq!(settings.status, 200, "{}", settings.text);
    assert_eq!(settings.data()["show_thinking"], true);
    Ok(())
}

fn delta<'a>(event: &'a Value, turn: &str) -> Option<&'a Value> {
    (event_turn_id(event) == Some(turn)
        && turn_event_kind(event) == Some("model.stream.text_delta"))
    .then_some(&event["payload"]["event"]["payload"])
}

async fn assistant(run: &External, turn: &str) -> Result<Value, HarnessError> {
    Ok(run
        .s
        .gw
        .messages("general")
        .await?
        .into_iter()
        .find(|m| m["role"] == "assistant" && m["turn_id"] == turn)
        .unwrap())
}

async fn live_reply(cli: Cli) -> Result<(), HarnessError> {
    let (run, release) = start_held(cli, "ED-01-02-03").await?;
    show_thinking(&run).await?;
    let live = LiveEvents::subscribe(&run.s.gw, 0).await?;
    let turn = run
        .s
        .gw
        .say_turn("general", "Read the file and answer.")
        .await?;
    let first = live
        .wait_for(WAIT, |event| {
            delta(event, &turn).is_some_and(|payload| payload["textDelta"] == "The ")
        })
        .await?;
    let events = live.snapshot();
    let mut before_answer = events.iter().take_while(|event| *event != &first);
    let interim = before_answer
        .find_map(|event| delta(event, &turn).filter(|p| p["textDelta"] == "I will check again. "))
        .unwrap();
    assert!(before_answer.any(|event| {
        let payload = &event["payload"]["event"]["payload"];
        event_turn_id(event) == Some(&turn)
            && turn_event_kind(event) == Some("model.stream.completed")
            && payload["status"] == "discarded"
            && payload["streamId"] == interim["streamId"]
    }));
    live.wait_for(WAIT, |event| {
        event["type"] == "turn.thinking"
            && event_turn_id(event) == Some(&turn)
            && event["payload"]["line"] == "Checking the file"
    })
    .await?;
    std::fs::write(release, "")?;
    live.wait_turn(&run.s.gw, "general", &turn, &["delivered"], WAIT)
        .await?;
    assert_eq!(assistant(&run, &turn).await?["text"], "The answer.");
    let stream_id = &delta(&first, &turn).unwrap()["streamId"];
    let events = live.snapshot();
    let last = events
        .iter()
        .filter_map(|event| delta(event, &turn))
        .next_back()
        .unwrap();
    assert_eq!(&last["streamId"], stream_id);
    let deltas: String = events
        .iter()
        .filter_map(|event| delta(event, &turn))
        .filter(|payload| payload["streamId"] == *stream_id)
        .filter_map(|payload| payload["textDelta"].as_str())
        .collect();
    assert_eq!(deltas, "The answer.");
    let messages = run.s.gw.messages("general").await?;
    let rows: Vec<_> = messages
        .iter()
        .flat_map(|m| m["turn_activity_rows"].as_array().into_iter().flatten())
        .collect();
    let thinking: Vec<_> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row["thinking_title"].is_string())
        .collect();
    assert_eq!(thinking.len(), 1, "{rows:?}");
    assert_eq!(thinking[0].1["thinking_title"], "Checking the file");
    let tool = rows
        .iter()
        .position(|row| row["safe_tool_name"] == "read_file")
        .unwrap();
    assert!(thinking[0].0 < tool, "{rows:?}");
    run.s.finish().await
}

async fn empty_thinking(cli: Cli) -> Result<(), HarnessError> {
    let run = start(
        cli,
        setup(cli, "ED-02", Access::FullAccess)?,
        json!([[{"stream":{"thinking":[""],"text":["Done."]}}]]),
    )
    .await?;
    show_thinking(&run).await?;
    let live = LiveEvents::subscribe(&run.s.gw, 0).await?;
    let turn = run.s.gw.say_turn("general", "Answer.").await?;
    live.wait_turn(&run.s.gw, "general", &turn, &["delivered"], WAIT)
        .await?;
    assert!(
        !live
            .snapshot()
            .iter()
            .any(|event| event["type"] == "turn.thinking")
    );
    let messages = run.s.gw.messages("general").await?;
    assert!(
        !messages
            .iter()
            .flat_map(|m| m["turn_activity_rows"].as_array().into_iter().flatten())
            .any(|row| row["thinking_title"].is_string()),
        "{messages:?}"
    );
    run.s.finish().await
}

async fn kept_text(cli: Cli) -> Result<(), HarnessError> {
    let run = start(cli, setup(cli, "ED-03", Access::FullAccess)?, json!([[
        {"stream":{"text":["Pick one."],"calls":[{"name":"ask_user","arguments":{
            "wait":false,"questions":[{"id":"format","eyebrow":"Output","title":"Which format?",
                "kind":"single","options":[{"id":"brief","label":"Brief"},{"id":"full","label":"Full"}]}]
        }}]}},
        {"stream":{"text":["Done."]}}
    ]])).await?;
    let turn = run
        .s
        .gw
        .say_turn("general", "Ask which format to use.")
        .await?;
    let ended = run.s.gw.wait_terminal("general", &turn, WAIT).await?;
    assert_eq!(ended["state"], "delivered", "{ended}");
    assert_eq!(assistant(&run, &turn).await?["text"], "Pick one.\n\nDone.");
    run.s.finish().await
}

async fn cancelled_reply(cli: Cli) -> Result<(), HarnessError> {
    let (run, _) = start_held(cli, "ED-04").await?;
    let live = LiveEvents::subscribe(&run.s.gw, 0).await?;
    let turn = run
        .s
        .gw
        .say_turn("general", "Read the file and answer.")
        .await?;
    live.wait_for(WAIT, |event| {
        delta(event, &turn).is_some_and(|payload| payload["textDelta"] == "The ")
    })
    .await?;
    let stopped = run
        .s
        .gw
        .post(&format!("/turns/{turn}/cancel"), json!({}))
        .await?;
    assert_eq!(stopped.status, 202, "{}", stopped.text);
    live.wait_turn(&run.s.gw, "general", &turn, &["cancelled"], WAIT)
        .await?;
    let message = assistant(&run, &turn).await?;
    let text = message["text"].as_str().unwrap();
    assert!(
        text.contains("The ") && !text.contains("I will look. "),
        "{message}"
    );
    run.s.finish().await
}

async fn refused_reply(cli: Cli) -> Result<(), HarnessError> {
    let run = start(
        cli,
        setup(cli, "ED-05", Access::FullAccess)?,
        json!([[{"stream":{"text":["Partial."],"stop_reason":"refusal"}}]]),
    )
    .await?;
    let (_, turn) = run.s.turn("general", "Answer.").await?;
    assert_eq!(turn["state"], "failed", "{turn}");
    assert_eq!(
        turn["safe_error_code"], "provider_response_refused",
        "{turn}"
    );
    run.s.finish().await
}

#[tokio::test]
async fn ed_06_claude_continues_cut_reply() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let cli = Cli::Claude;
    let run = start(
        cli,
        setup(cli, "ED-06", Access::FullAccess)?,
        json!([[
            {"stream":{"text":["one hund"],"stop_reason":"max_tokens"}},
            {"stream":{"text":["red one"]}}
        ]]),
    )
    .await?;
    let live = LiveEvents::subscribe(&run.s.gw, 0).await?;
    let turn = run.s.gw.say_turn("general", "Answer.").await?;
    live.wait_turn(&run.s.gw, "general", &turn, &["delivered"], WAIT)
        .await?;
    assert_eq!(assistant(&run, &turn).await?["text"], "one hundred one");
    let events = live.snapshot();
    let deltas: Vec<_> = events
        .iter()
        .filter_map(|event| delta(event, &turn))
        .collect();
    let stream_id = &deltas.first().unwrap()["streamId"];
    assert!(
        deltas
            .iter()
            .all(|payload| &payload["streamId"] == stream_id)
    );
    let text: String = deltas
        .iter()
        .map(|payload| payload["textDelta"].as_str().unwrap())
        .collect();
    assert_eq!(text, "one hundred one");
    run.s.finish().await
}

async fn truncated_reply(cli: Cli) -> Result<(), HarnessError> {
    let run = start(
        cli,
        setup(cli, "ED-07", Access::FullAccess)?,
        json!([[{"stream":{"text":["Partial."],"stop_reason":"max_tokens"}}]]),
    )
    .await?;
    let (_, turn) = run.s.turn("general", "Answer.").await?;
    assert_eq!(turn["state"], "failed", "{turn}");
    assert_eq!(
        turn["safe_error_code"], "provider_output_truncated",
        "{turn}"
    );
    run.s.finish().await
}

#[tokio::test]
async fn ed_10_claude_reports_exhausted_continuation() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let cli = Cli::Claude;
    let run = start(
        cli,
        setup(cli, "ED-10", Access::FullAccess)?,
        json!([[
            {"stream":{"text":["part one "],"stop_reason":"max_tokens"}},
            {"stream":{"text":["part two"],"stop_reason":"max_tokens"}},
            {"notice":"API Error: ..."}
        ]]),
    )
    .await?;
    let live = LiveEvents::subscribe(&run.s.gw, 0).await?;
    let turn = run.s.gw.say_turn("general", "Answer.").await?;
    let ended = live
        .wait_turn(&run.s.gw, "general", &turn, &["failed"], WAIT)
        .await?;
    assert_eq!(
        ended["safe_error_code"], "provider_output_truncated",
        "{ended}"
    );
    assert!(
        !live
            .snapshot()
            .iter()
            .filter_map(|event| delta(event, &turn))
            .any(|payload| { payload["textDelta"].as_str().unwrap().contains("API Error") })
    );
    let messages = run.s.gw.messages("general").await?;
    assert!(
        !messages.iter().any(|message| {
            message["role"] == "assistant"
                && message["turn_id"] == turn
                && message["text"].as_str().unwrap().contains("API Error")
        }),
        "{messages:?}"
    );
    run.s.finish().await
}

#[tokio::test]
async fn ed_08_claude_waits_before_next_reply() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    chat_waits_after_delegating(
        Cli::Claude,
        "ED-08",
        json!({"stream":{"text":["interim-words"]}}),
    )
    .await
}

async fn waits_despite_refusal(cli: Cli) -> Result<(), HarnessError> {
    chat_waits_after_delegating(
        cli,
        "ED-09",
        json!({"stream":{"text":["interim-words"],"stop_reason":"refusal"}}),
    )
    .await
}

both! {
    live_reply: ed_01_02_03_claude_live_reply, ed_01_02_03_agy_live_reply;
    empty_thinking: ed_02_claude_empty_thinking, ed_02_agy_empty_thinking;
    kept_text: ed_03_claude_kept_text, ed_03_agy_kept_text;
    cancelled_reply: ed_04_claude_cancelled_reply, ed_04_agy_cancelled_reply;
    refused_reply: ed_05_claude_refused_reply, ed_05_agy_refused_reply;
    truncated_reply: ed_07_claude_truncated_reply, ed_07_agy_truncated_reply;
    waits_despite_refusal: ed_09_claude_waits_despite_refusal, ed_09_agy_waits_despite_refusal;
}
