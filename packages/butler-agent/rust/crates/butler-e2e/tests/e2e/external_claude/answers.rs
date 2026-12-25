//! What claude is told when a card is answered or changed, and what the
//! resumed turn still remembers.

use std::path::{Path, PathBuf};

use butler_e2e::e2e::{
    HarnessError,
    scenario::{Access, Scenario},
};
use serde_json::{Value, json};

use super::tools::{RAN_NOTE, blocks, call, earlier, journal, second_card, setup, write};
use super::{finished, logged, reply, start_claude};
use crate::access_tiers::{delivered, paused};

fn questions() -> Value {
    json!([{"id":"format","eyebrow":"Output","title":"Which format?","kind":"single",
        "allow_custom":true,
        "options":[{"id":"brief","label":"Brief"},{"id":"full","label":"Full"}]}])
}

fn read(path: &str) -> Value {
    call("read_file", &json!({ "requests": [{ "path": path }] }))
}

/// Answers the question card `turn` waits on.
async fn answer(s: &Scenario, turn: &str, answer: &Value) -> Result<(), HarnessError> {
    let view = s.gw.get("/session-view?session_id=general").await?;
    let card = &view.data()["pending_questions"][0];
    let reference = card["request_ref"].as_str().expect("question card");
    let path = format!("/authority-requests/{reference}/answer?session_id=general");
    let sent = s.gw.post(&path, answer.clone()).await?;
    assert_eq!(sent.status, 202, "{}", sent.text);
    delivered(s, "general", turn).await
}

/// Decides the approval card, leaving any open question card alone.
async fn decide(s: &Scenario, action: &str) -> Result<(), HarnessError> {
    let cards = s.gw.approval_requests("general").await?;
    let card = cards
        .iter()
        .find(|card| card["category"] != "ask_user")
        .expect("approval card");
    let reference = card["request_ref"].as_str().expect("request ref");
    let body = match action {
        "modify" => json!({"instruction": "use another name"}),
        _ => json!({}),
    };
    let path = format!("/authority-requests/{reference}/{action}?session_id=general");
    let sent = s.gw.post(&path, body).await?;
    assert_eq!(sent.status, 202, "{}", sent.text);
    Ok(())
}

/// The reply of a turn that waited for a card: its last assistant message.
async fn resumed_reply(s: &Scenario, turn: &str) -> Result<String, HarnessError> {
    let messages = s.gw.messages("general").await?;
    let last = messages
        .iter()
        .rfind(|m| m["turn_id"] == turn && m["role"] == "assistant")
        .expect("assistant message");
    Ok(last["text"].as_str().unwrap_or_default().to_owned())
}

/// CLA-18: the block that follows an answered or skipped `ask_user` card is the
/// user's response, also when calls of the same reply ran before the card.
#[tokio::test]
async fn cla_18_a_card_answer_reaches_claude_as_the_users_words() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let ask = call("ask_user", &json!({ "questions": questions() }));
    let script = json!([
        [ask, { "say": "should-not-deliver" }],
        [{ "say": "answered" }],
        [ask, { "say": "should-not-deliver" }],
        [{ "say": "skipped" }],
        [{ "reply": [read("one.txt")["call"], ask["call"]] }, { "say": "should-not-deliver" }],
        [{ "say": "after a read" }]
    ]);
    let setup = setup("CLA-18", Access::AskExceptReads)?;
    std::fs::write(
        setup.sandbox.chat_folder("general")?.join("one.txt"),
        "seen",
    )?;
    let (s, log_path) = start_claude(setup, script).await?;
    let cases = [
        ("answered", json!(["full"]), false, ""),
        ("skipped", json!([]), true, ""),
        ("after a read", json!(["full"]), false, RAN_NOTE),
    ];
    for (index, (said, selected, skipped, note)) in cases.into_iter().enumerate() {
        let turn = paused(&s, "general", "Ask me which format").await?;
        let answers = json!([{"id":"format","selected":selected,"custom":null,"skipped":skipped}]);
        answer(&s, &turn, &json!({"status":"answered","answers":answers})).await?;
        assert_eq!(resumed_reply(&s, &turn).await?, said);
        let response = format!(
            r#"The user's response:
{{"ok":true,"output":{{"tool_name":"ask_user","ok":true,"response":{{"status":"answered","answers":[{{"id":"format","selected":{selected},"custom":null,"skipped":{skipped}}}]}}}}}}"#
        );
        let space = if note.is_empty() { "" } else { " " };
        let mut expected = vec![
            format!(
                "The user responded to your `ask_user` card. Calls of the same reply that had not run by then were not run.{space}{note} The next block is their response: the user's own words. Continue the task."
            ),
            response,
        ];
        if !note.is_empty() {
            expected.push(earlier(&log_path, "seen")?);
        }
        assert_eq!(blocks(&log_path, index * 2 + 1)?, expected, "{said}");
    }
    s.finish().await
}

/// A conversation with one open question, and claude's next launches built
/// around a `resolve_ask` of it.
async fn open_ask(
    name: &str,
    launches: impl Fn(Value) -> Vec<Value>,
) -> Result<(Scenario, PathBuf), HarnessError> {
    let ask = call(
        "ask_user",
        &json!({"wait": false, "questions": questions()}),
    );
    let opening = json!([ask, { "say": "asked" }]);
    let setup = setup(name, Access::AskExceptReads)?;
    let folder = setup.sandbox.chat_folder("general")?;
    std::fs::write(folder.join("one.txt"), "outside words")?;
    let script_path = setup.sandbox.home.join("fake-claude-script.json");
    let (s, log_path) = start_claude(setup, json!([opening])).await?;
    finished(&s, "Keep the format open").await?;
    let asks = s.gw.get("/sessions/general/pending-asks").await?;
    let id = asks.data()["asks"][0]["ask_id"].clone();
    assert!(id.is_string(), "{}", asks.text);
    let resolve = call(
        "resolve_ask",
        &json!({"ask_id":id,"outcome":"answered","answer":"full","quote":"the full one"}),
    );
    let mut script = vec![opening];
    script.extend(launches(resolve));
    std::fs::write(script_path, json!(script).to_string())?;
    Ok((s, log_path))
}

/// Runs a turn through a card per action.
async fn cards(s: &Scenario, actions: &[&str]) -> Result<(), HarnessError> {
    let turn = paused(s, "general", "Write it, the full one").await?;
    for (index, action) in actions.iter().enumerate() {
        if index > 0 {
            second_card(s, &turn).await?;
        }
        decide(s, action).await?;
    }
    delivered(s, "general", &turn).await
}

/// The result of claude's last call, and how many asks are still open.
async fn settlement(s: &Scenario, log_path: &Path) -> Result<(String, Value), HarnessError> {
    let result = logged(log_path, "tool_result")?.pop().expect("a result");
    let asks = s.gw.get("/sessions/general/pending-asks").await?;
    Ok((result, asks.data()["open_count"].clone()))
}

fn assert_refused((result, open): &(String, Value)) {
    assert!(result.contains(r#""code":"untrusted_context""#), "{result}");
    assert_eq!(*open, json!(1), "{result}");
}

fn assert_settled((result, open): &(String, Value)) {
    assert!(result.contains(r#""state":"resolved_in_chat""#), "{result}");
    assert_eq!(*open, json!(0), "{result}");
}

/// CLA-19: a denied card does not clear that the turn read outside content;
/// the user's next message can still settle the question.
#[tokio::test]
async fn cla_19_read_mark_survives_a_denied_card() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, log_path) = open_ask("CLA-19-DENY", |resolve| {
        vec![
            json!([read("one.txt"), write("a.txt"), { "say": "should-not-deliver" }]),
            json!([resolve, { "say": "denied" }]),
            json!([resolve, { "say": "settled" }]),
        ]
    })
    .await?;
    cards(&s, &["deny"]).await?;
    assert_refused(&settlement(&s, &log_path).await?);
    finished(&s, "I want the full one").await?;
    assert_settled(&settlement(&s, &log_path).await?);
    s.finish().await
}

/// CLA-19: nor does a card answered with a change.
#[tokio::test]
async fn cla_19_read_mark_survives_a_changed_card() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, log_path) = open_ask("CLA-19-MODIFY", |resolve| {
        vec![
            json!([read("one.txt"), write("a.txt"), { "say": "should-not-deliver" }]),
            json!([resolve, { "say": "changed" }]),
        ]
    })
    .await?;
    cards(&s, &["modify"]).await?;
    assert_refused(&settlement(&s, &log_path).await?);
    s.finish().await
}

/// CLA-19: the mark outlives a second card of the resumed run.
#[tokio::test]
async fn cla_19_read_mark_survives_two_cards() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, log_path) = open_ask("CLA-19-TWICE", |resolve| {
        vec![
            json!([read("one.txt"), write("a.txt"), { "say": "should-not-deliver" }]),
            json!([write("b.txt"), { "say": "should-not-deliver" }]),
            json!([resolve, { "say": "denied twice" }]),
        ]
    })
    .await?;
    cards(&s, &["deny", "deny"]).await?;
    assert_refused(&settlement(&s, &log_path).await?);
    s.finish().await
}

/// CLA-19: a turn that read nothing still settles after a card.
#[tokio::test]
async fn cla_19_a_turn_that_read_nothing_settles_after_a_card() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, log_path) = open_ask("CLA-19-CONTROL", |resolve| {
        vec![
            json!([write("a.txt"), { "say": "should-not-deliver" }]),
            json!([resolve, { "say": "denied" }]),
        ]
    })
    .await?;
    cards(&s, &["deny"]).await?;
    assert_settled(&settlement(&s, &log_path).await?);
    s.finish().await
}

/// CLA-20: a change asked for mid-reply tells claude the user's words and hands
/// back what had run; neither the parked call nor a later one runs.
#[tokio::test]
async fn cla_20_changed_card_hands_back_what_ran() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let script = json!([
        [
            { "reply": [read("one.txt")["call"], write("parked.txt")["call"], write("last.txt")["call"]] },
            { "say": "should-not-deliver" }
        ],
        [{ "say": "changed" }]
    ]);
    let setup = setup("CLA-20", Access::AskExceptReads)?;
    let folder = setup.sandbox.chat_folder("general")?;
    std::fs::write(folder.join("one.txt"), "first words")?;
    let (s, log_path) = start_claude(setup, script).await?;
    let turn = paused(&s, "general", "Read and write").await?;
    decide(&s, "modify").await?;
    delivered(&s, "general", &turn).await?;
    assert_eq!(reply(&s, &turn).await?, "changed");
    assert_eq!(
        blocks(&log_path, 1)?,
        [
            format!(
                "The user did not approve `write_file` and said: use another name. Calls of the same reply that had not run by then were not run. {RAN_NOTE} Continue accordingly."
            ),
            earlier(&log_path, "first words")?,
        ]
    );
    for path in ["parked.txt", "last.txt"] {
        assert!(!folder.join(path).exists(), "{path}");
    }
    assert_eq!(
        journal(&s, &turn)?,
        ["read_file one.txt", "write_file parked.txt"]
    );
    s.finish().await
}
