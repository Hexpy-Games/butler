//! Delete approval cards, conversation grants and outside content.
use super::*;
use crate::access_tiers::authority::{approve, delivered};
use crate::ask_user::stub::questions;
use crate::ask_user_support::reply;
use butler_e2e::e2e::{cassette::ResponseRecord, gateway::turn_id_of, provider::is_title_request};

/// Asks to delete `ids` from `chat` and expects the turn to wait on a card.
async fn waiting(
    s: &Scenario,
    chat: &str,
    call: &str,
    ids: &[&str],
) -> Result<String, HarnessError> {
    let turn = manage(s, chat, call, json!({"action":"delete","session_ids":ids})).await?;
    assert_eq!(turn_state(&turn), "waiting_for_form", "{turn}");
    Ok(turn_id_of(&turn).expect("turn id").into())
}

/// Asks to delete `id` from general and allows it for the conversation.
async fn grant(s: &Scenario, call: &str, id: &str) -> Result<(), HarnessError> {
    let turn = waiting(s, "general", call, &[id]).await?;
    approve(s, "general", "allow", Some("conversation")).await?;
    delivered(s, "general", &turn).await?;
    assert_eq!(session(s, id).await, None);
    Ok(())
}

#[tokio::test]
async fn ses_03_delete_card_names_every_chat() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("SES-03", Access::AskExceptReads).await?;
    let first = chat(&s, "Quarterly notes").await?;
    let second = chat(&s, "Trip plan").await?;
    let reply =
        s.gw.patch(
            &format!("/sessions/{first}"),
            json!({"title":"Annual notes"}),
        )
        .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    let turn = waiting(&s, "general", "delete", &[&first, &second]).await?;
    let cards = s.gw.approval_requests("general").await?;
    assert_eq!(cards.len(), 1, "{cards:?}");
    let approval = &cards[0]["approval"];
    assert_eq!(approval["action_kind"], "manage_conversation", "{cards:?}");
    assert_eq!(approval["count"], 2, "{cards:?}");
    assert_eq!(
        approval["operation"]["targets"],
        json!(["Annual notes", "Trip plan"]),
        "{cards:?}"
    );
    approve(&s, "general", "deny", None).await?;
    delivered(&s, "general", &turn).await?;
    for id in [&first, &second] {
        assert!(session(&s, id).await.is_some(), "{id} is gone");
    }
    s.finish().await
}

#[tokio::test]
async fn ses_04_grant_covers_this_chat_only() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("SES-04", Access::AskExceptReads).await?;
    let gone = chat(&s, "First errand").await?;
    let covered = chat(&s, "Second errand").await?;
    let elsewhere = chat(&s, "Housekeeping").await?;
    let kept = chat(&s, "Third errand").await?;
    grant(&s, "delete-a", &gone).await?;
    let turn = manage(
        &s,
        "general",
        "delete-b",
        json!({"action":"delete","session_ids":[covered]}),
    )
    .await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    let cards = s.gw.approval_requests("general").await?;
    assert!(cards.is_empty(), "{cards:?}");
    assert_eq!(session(&s, &covered).await, None);
    waiting(&s, &elsewhere, "delete-d", &[&kept]).await?;
    assert!(session(&s, &kept).await.is_some(), "{kept} is gone");
    s.finish().await
}

/// The targets of the only card in general.
async fn targets(s: &Scenario) -> Result<Value, HarnessError> {
    let cards = s.gw.approval_requests("general").await?;
    assert_eq!(cards.len(), 1, "{cards:?}");
    Ok(cards[0]["approval"]["operation"]["targets"].clone())
}

#[tokio::test]
async fn ses_03_card_shows_a_title_the_tool_changed() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("SES-03-TITLE", Access::AskExceptReads).await?;
    let id = chat(&s, "Tax records").await?;
    let arguments = json!({"action":"rename","session_ids":[id],"title":"Empty chat"});
    let turn = manage(&s, "general", "rename", arguments).await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    let turn = waiting(&s, "general", "delete-renamed", &[&id]).await?;
    assert_eq!(targets(&s).await?, json!(["Empty chat (Tax records)"]));
    approve(&s, "general", "deny", None).await?;
    delivered(&s, "general", &turn).await?;
    let reply =
        s.gw.patch(&format!("/sessions/{id}"), json!({"title":"Receipts"}))
            .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    waiting(&s, "general", "delete-again", &[&id]).await?;
    assert_eq!(targets(&s).await?, json!(["Receipts"]));
    s.finish().await
}

#[tokio::test]
async fn ses_05_turns_butler_starts_ask_for_a_delete() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("SES-05-STARTED", Access::FullAccess).await?;
    let id = chat(&s, "Errand").await?;
    let (_, turn) = s.turn("general", "Note the plan").await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    let delete = json!({"id":"delete","name":MANAGE,
        "arguments":{"action":"delete","session_ids":[id]}});
    let spec = json!({"id":"start","name":"start_topic_conversation","arguments":{
        "title":"Follow-up","destination":"chat","follow_up":format!("fixture-call:{delete}")}});
    // The scripted model reads the last marker: escape the one in `follow_up`.
    let spec = spec
        .to_string()
        .replace("\"fixture-call:", "\"fixture\\u002dcall:");
    let turn =
        s.gw.say_turn("general", &format!("fixture-call:{spec}"))
            .await?;
    delivered(&s, "general", &turn).await?;
    let started = until(async || {
        let reply = s.gw.get("/sessions").await?;
        Ok(reply.data()["sessions"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["title"] == "Follow-up"))
            .and_then(|row| row["id"].as_str())
            .map(str::to_owned)
            .ok_or_else(|| reply.text.clone()))
    })
    .await?;
    until(async || {
        let turns = s.gw.turns(&started).await?;
        Ok(turns
            .iter()
            .any(|turn| turn_state(turn) == "waiting_for_form")
            .then_some(())
            .ok_or_else(|| format!("{turns:?}")))
    })
    .await?;
    let cards = s.gw.approval_requests(&started).await?;
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(
        cards[0]["approval"]["action_kind"], "manage_conversation",
        "{cards:?}"
    );
    assert_ne!(cards[0]["reason"], "authority.taintReason", "{cards:?}");
    assert!(session(&s, &id).await.is_some(), "{id} is gone");
    s.finish().await
}

async fn web_setup(name: &str, access: Access) -> Result<Scenario, HarnessError> {
    let s = setup(name, access).await?;
    let path = s.sandbox.data.join("butler.config.json");
    let mut config: Value = serde_json::from_slice(&std::fs::read(&path)?)?;
    config["webSearch"] =
        json!({"provider":"mock", "readerBackend":"disabled", "planning":{"enabled":false}});
    std::fs::write(path, serde_json::to_vec(&config)?)?;
    Ok(s)
}

/// A request whose management call comes after a web search.
fn after_search(call: &str, arguments: &Value) -> String {
    let first = json!({"id":format!("search-{call}"),"name":"web_search",
        "arguments":{"query":"research"}});
    let spec = json!({"id":call,"name":MANAGE,"arguments":arguments,"first":first});
    format!("fixture-call:{spec}")
}

async fn outside_content_asks_under_full_access() -> Result<(), HarnessError> {
    let s = web_setup("SES-05-FULL", Access::FullAccess).await?;
    let a = chat(&s, "First errand").await?;
    let b = chat(&s, "Second errand").await?;
    // Without outside content, before any search reaches this conversation.
    let arguments = json!({"action":"delete","session_ids":[b]});
    let turn = manage(&s, "general", "clean", arguments).await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    let cards = s.gw.approval_requests("general").await?;
    assert!(cards.is_empty(), "{cards:?}");
    assert_eq!(session(&s, &b).await, None);
    let text = after_search("tainted", &json!({"action":"delete","session_ids":[a]}));
    let turn = s.gw.say_turn("general", &text).await?;
    let turn =
        s.gw.wait_turn(
            "general",
            &turn,
            &["waiting_for_form", "failed", "delivered"],
            Duration::from_secs(30),
        )
        .await?;
    assert_eq!(turn_state(&turn), "waiting_for_form", "{turn}");
    assert!(session(&s, &a).await.is_some(), "{a} is gone");
    s.finish().await
}

/// Allows web search cards once until the delete card shows.
async fn delete_card(s: &Scenario) -> Result<(), HarnessError> {
    until(async || {
        let cards = s.gw.approval_requests("general").await?;
        match cards
            .first()
            .map(|card| &card["approval"]["action_kind"])
            .and_then(Value::as_str)
        {
            Some("manage_conversation") => return Ok(Ok(())),
            Some("web_request") => approve(s, "general", "allow", Some("once")).await?,
            _ => {}
        }
        Ok(Err(format!("{cards:?}")))
    })
    .await
}

async fn outside_content_asks_despite_the_grant() -> Result<(), HarnessError> {
    let s = web_setup("SES-05-GRANT", Access::AskExceptReads).await?;
    let a = chat(&s, "First errand").await?;
    let b = chat(&s, "Second errand").await?;
    grant(&s, "granted", &a).await?;
    let text = after_search("tainted", &json!({"action":"delete","session_ids":[b]}));
    s.gw.say_turn("general", &text).await?;
    delete_card(&s).await?;
    assert!(session(&s, &b).await.is_some(), "{b} is gone");
    s.finish().await
}

async fn outside_content_allows_a_rename() -> Result<(), HarnessError> {
    let s = web_setup("SES-05-RENAME", Access::FullAccess).await?;
    let a = chat(&s, "First errand").await?;
    let arguments = json!({"action":"rename","session_ids":[a],"title":"Renamed"});
    let text = after_search("rename", &arguments);
    let turn = s.gw.say_turn("general", &text).await?;
    delivered(&s, "general", &turn).await?;
    let cards = s.gw.approval_requests("general").await?;
    assert!(cards.is_empty(), "{cards:?}");
    let row = session(&s, &a).await.expect("chat row");
    assert_eq!(row["title"], "Renamed", "{row}");
    s.finish().await
}

#[tokio::test]
async fn ses_05_outside_content_asks_again() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    outside_content_asks_under_full_access().await?;
    outside_content_asks_despite_the_grant().await?;
    outside_content_allows_a_rename().await
}

#[tokio::test]
async fn ses_05_an_accepted_plan_counts_as_posted_by_the_app() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("SES-05-PLAN", Access::FullAccess).await?;
    s.provider()?
        .set_chat_responder(crate::plan_mode::stub::respond);
    let controls = json!({"plan_mode":true});
    let reply = s.gw.patch("/sessions/general/controls", controls).await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    let spec = json!({"title":"Tidy up","text":"Tidy the notes."});
    let (turn, _) = s.turn("general", &format!("fixture-plan:{spec}")).await?;
    let messages = s.gw.messages("general").await?;
    let proposal = messages
        .iter()
        .find(|row| row["role"] == "assistant" && row["turn_id"] == turn)
        .and_then(|row| row["id"].as_str())
        .unwrap_or_else(|| panic!("no reply: {messages:?}"));
    let path = format!("/sessions/general/plan-proposals/{proposal}/accept");
    let reply = s.gw.post(&path, json!({})).await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    let db = rusqlite::Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
    let app_posted: i64 = db.query_row(
        "SELECT app_posted FROM session_queued_messages \
         WHERE json_extract(control_resolution_json,'$.proposal_message_id')=?1",
        [proposal],
        |row| row.get(0),
    )?;
    assert_eq!(app_posted, 1, "the continuation counts as sent by the user");
    s.finish().await
}

/// Has the model ask a question in general and puts it off; returns the question.
pub(crate) async fn put_off(s: &Scenario, call: &str) -> Result<Value, HarnessError> {
    let turn = ask(s, "general", call, "ask_user", questions()).await?;
    assert_eq!(turn_state(&turn), "waiting_for_form", "{turn}");
    let view = s.gw.get("/session-view?session_id=general").await?;
    let question = view.data()["pending_questions"][0].clone();
    reply(s, &question, json!({"status":"deferred"})).await?;
    delivered(s, "general", turn_id_of(&turn).expect("turn id")).await?;
    Ok(question)
}

/// Answers a put off question with a typed request to delete `id`, and returns
/// the turn that the App's answer message starts, once it stops.
async fn answer_later(
    s: &Scenario,
    question: &Value,
    call: &str,
    id: &str,
) -> Result<Value, HarnessError> {
    let before = latest_turn(s).await?["id"].clone();
    send_answer(s, question, call, id).await?;
    next_stopped(s, &before).await
}

pub(crate) async fn latest_turn(s: &Scenario) -> Result<Value, HarnessError> {
    Ok(s.gw.get("/session-view?session_id=general").await?.data()["latest_turn"].clone())
}

/// Sends the answer to a put off question: a typed request to delete `id`.
pub(crate) async fn send_answer(
    s: &Scenario,
    question: &Value,
    call: &str,
    id: &str,
) -> Result<(), HarnessError> {
    let spec = json!({"id":call,"name":MANAGE,
        "arguments":{"action":"delete","session_ids":[id]}});
    let answer = json!({"id":"format","selected":[],"custom":format!("fixture-call:{spec}"),
        "skipped":false});
    reply(s, question, json!({"status":"answered","answers":[answer]})).await?;
    Ok(())
}

/// The first turn after `before` in general, once it stops.
pub(crate) async fn next_stopped(s: &Scenario, before: &Value) -> Result<Value, HarnessError> {
    until(async || {
        let turn = latest_turn(s).await?;
        let stopped = ["waiting_for_form", "failed", "delivered"].contains(&turn_state(&turn));
        Ok((turn["id"] != *before && stopped)
            .then(|| turn.clone())
            .ok_or_else(|| turn.to_string()))
    })
    .await
}

/// Expects `turn` to wait on the delete card of `id`, then denies it.
async fn asks_then_deny(s: &Scenario, turn: &Value, id: &str) -> Result<(), HarnessError> {
    assert_eq!(turn_state(turn), "waiting_for_form", "no card: {turn}");
    let cards = s.gw.approval_requests("general").await?;
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(
        cards[0]["approval"]["action_kind"], "manage_conversation",
        "{cards:?}"
    );
    assert_ne!(cards[0]["reason"], "authority.taintReason", "{cards:?}");
    assert!(session(s, id).await.is_some(), "{id} is gone");
    approve(s, "general", "deny", None).await?;
    delivered(s, "general", turn_id_of(turn).expect("turn id")).await?;
    assert!(session(s, id).await.is_some(), "{id} is gone");
    Ok(())
}

/// A model that is unavailable for every chat round.
pub(crate) fn unavailable(body: &Value) -> Option<ResponseRecord> {
    (!is_title_request(body)).then(|| ResponseRecord {
        status: 503,
        headers: vec![],
        chunks: vec![],
    })
}

#[tokio::test]
async fn ses_05_a_later_answer_asks_for_a_delete() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("SES-05-LATER", Access::FullAccess).await?;
    let id = chat(&s, "Errand").await?;
    let question = put_off(&s, "ask-later").await?;
    let turn = answer_later(&s, &question, "delete-later", &id).await?;
    asks_then_deny(&s, &turn, &id).await?;
    // Retry resends the answer message under a new client id.
    let question = put_off(&s, "ask-retried").await?;
    s.provider()?.set_chat_responder(unavailable);
    let failed = answer_later(&s, &question, "delete-retried", &id).await?;
    assert_eq!(turn_state(&failed), "failed", "{failed}");
    assert_eq!(failed["retryable"], true, "{failed}");
    s.provider()?.set_chat_responder(stub::respond);
    let failed = turn_id_of(&failed).expect("turn id");
    let path = format!("/turns/{failed}/retry-current");
    let retry = s.gw.post(&path, json!({})).await?;
    assert_eq!(retry.status, 202, "{}", retry.text);
    let retried = s.gw.accepted_turn(retry.data()).await?;
    let retried =
        s.gw.wait_turn(
            "general",
            &retried,
            &["waiting_for_form", "failed", "delivered"],
            Duration::from_secs(30),
        )
        .await?;
    // It keeps its place among the user's rows after a Stop.
    let db = rusqlite::Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
    let app_posted: i64 = db.query_row(
        "SELECT app_posted FROM session_queued_messages WHERE turn_id=?1",
        [turn_id_of(&retried).expect("turn id")],
        |row| row.get(0),
    )?;
    assert_eq!(
        app_posted, 0,
        "the retried answer counts as posted by the App"
    );
    asks_then_deny(&s, &retried, &id).await?;
    s.finish().await
}

#[tokio::test]
async fn ses_05_an_edited_later_answer_asks_for_a_delete() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("SES-05-EDITED", Access::FullAccess).await?;
    let id = chat(&s, "Errand").await?;
    let question = put_off(&s, "ask-later").await?;
    // A running turn holds the answer in the queue.
    let gate = s.provider()?.hold_turn_reply("Hold the queue");
    let accepted = s.gw.say("general", "Hold the queue").await?;
    let holding = json!(s.gw.accepted_turn(&accepted).await?);
    send_answer(&s, &question, "delete-edited", &id).await?;
    let queue = s.gw.get("/session-queue?chat_id=general").await?;
    let rows = queue.data()["queued_messages"].as_array().expect("queue");
    let row = rows.iter().find(|row| row["state"] == "queued");
    let row = row.unwrap_or_else(|| panic!("no queued answer: {}", queue.text));
    let path = format!("/session-queue/{}", row["id"].as_str().expect("row id"));
    let edit = s.gw.patch(&path, json!({"reasoning_effort":"low"})).await?;
    assert_eq!(edit.status, 200, "{}", edit.text);
    gate.release();
    let turn = next_stopped(&s, &holding).await?;
    asks_then_deny(&s, &turn, &id).await?;
    s.finish().await
}
