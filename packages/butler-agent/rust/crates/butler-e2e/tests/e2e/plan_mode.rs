//! Plan mode: a turn that changes nothing, and the proposal the user accepts.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "E2E assertions"
)]
mod accepted;
mod gate;
mod origins;
mod proposal;
pub(crate) mod stub;
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    gateway::{Reply, turn_id_of, turn_state},
    provider::is_title_request,
    scenario::{Access, Scenario, Setup},
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const APP_DB: &str = "app-server/butler-client.sqlite";
/// The message the App queues when a proposal is accepted.
const CARRY_OUT: &str = "Go ahead with this plan.";
const ACCEPTED_HEADING: &str = "## Accepted proposal (plan mode)";
const STOPPED: &[&str] = &["waiting_for_form", "failed", "delivered"];

async fn setup(name: &str, access: Access) -> Result<Scenario, HarnessError> {
    let s = Setup::new(name)?
        .access(access)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .start()
        .await?;
    s.provider()?.set_chat_responder(stub::respond);
    Ok(s)
}

async fn new_chat(s: &Scenario, title: &str) -> Result<String, HarnessError> {
    let reply =
        s.gw.post("/sessions", json!({"title":title,"kind":"chat"}))
            .await?;
    assert_eq!(reply.status, 201, "{}", reply.text);
    Ok(reply.data()["session"]["id"].as_str().unwrap().into())
}

pub(crate) async fn plan_mode(s: &Scenario, chat: &str, on: bool) -> Result<(), HarnessError> {
    let path = format!("/sessions/{chat}/controls");
    let reply = s.gw.patch(&path, json!({"plan_mode":on})).await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    Ok(())
}

/// Sends `text` and returns its turn once it stops.
async fn stopped_turn(s: &Scenario, chat: &str, text: &str) -> Result<Value, HarnessError> {
    let id = s.gw.say_turn(chat, text).await?;
    s.gw.wait_turn(chat, &id, STOPPED, Duration::from_secs(30))
        .await
}

fn id_of(turn: &Value) -> String {
    turn_id_of(turn).expect("turn id").into()
}

/// The delivered reply of `turn`.
async fn reply_of(s: &Scenario, chat: &str, turn: &str) -> Result<Value, HarnessError> {
    let messages = s.gw.messages(chat).await?;
    Ok(messages
        .iter()
        .find(|row| row["role"] == "assistant" && row["turn_id"] == turn)
        .unwrap_or_else(|| panic!("no reply for {turn}: {messages:?}"))
        .clone())
}

/// Has the model reply with `spec` (see [`stub::respond`]); returns the reply.
async fn planned(s: &Scenario, chat: &str, spec: Value) -> Result<Value, HarnessError> {
    let turn = stopped_turn(s, chat, &format!("fixture-plan:{spec}")).await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    reply_of(s, chat, &id_of(&turn)).await
}

/// A reply stored as a pending proposal.
pub(crate) async fn propose(
    s: &Scenario,
    chat: &str,
    title: &str,
    text: &str,
) -> Result<Value, HarnessError> {
    let reply = planned(s, chat, json!({"title":title,"text":text})).await?;
    assert_eq!(
        reply["plan_proposal"],
        json!({"title":title,"status":"pending"}),
        "{reply}"
    );
    Ok(reply)
}

async fn accept(s: &Scenario, chat: &str, message: &str) -> Result<Reply, HarnessError> {
    let path = format!("/sessions/{chat}/plan-proposals/{message}/accept");
    s.gw.post(&path, json!({})).await
}

pub(crate) async fn accept_ok(
    s: &Scenario,
    chat: &str,
    proposal: &Value,
) -> Result<Value, HarnessError> {
    let reply = accept(s, chat, proposal["id"].as_str().unwrap()).await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    Ok(reply.data().clone())
}

async fn turn_ids(s: &Scenario, chat: &str) -> Result<Vec<String>, HarnessError> {
    Ok(s.gw.turns(chat).await?.iter().map(id_of).collect())
}

/// Polls until `probe` answers `Ok`; its `Err` is the state seen last.
async fn until<T>(
    mut probe: impl AsyncFnMut() -> Result<Result<T, String>, HarnessError>,
) -> Result<T, HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match probe().await? {
            Ok(value) => return Ok(value),
            Err(last) => assert!(Instant::now() < deadline, "timed out: {last}"),
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The first turn not in `before`, once it reaches one of `states`.
async fn next_turn(
    s: &Scenario,
    chat: &str,
    before: &[String],
    states: &[&str],
) -> Result<Value, HarnessError> {
    until(async || {
        let turns = s.gw.turns(chat).await?;
        Ok(turns
            .iter()
            .find(|turn| !before.contains(&id_of(turn)) && states.contains(&turn_state(turn)))
            .cloned()
            .ok_or_else(|| format!("{turns:?}")))
    })
    .await
}

/// The model requests after the first `start`, without title requests.
fn requests_since(s: &Scenario, start: usize) -> Result<Vec<Value>, HarnessError> {
    let mut requests = s.provider()?.requests_since(start);
    requests.retain(|body| !is_title_request(body));
    Ok(requests)
}

fn app_db(s: &Scenario) -> Result<rusqlite::Connection, HarnessError> {
    Ok(rusqlite::Connection::open(s.sandbox.data.join(APP_DB))?)
}

fn queue_rows(s: &Scenario, chat: &str) -> Result<i64, HarnessError> {
    Ok(app_db(s)?.query_row(
        "SELECT count(*) FROM session_queued_messages WHERE chat_id=?1",
        [chat],
        |row| row.get(0),
    )?)
}

async fn no_cards(s: &Scenario, chat: &str) -> Result<(), HarnessError> {
    let cards = s.gw.approval_requests(chat).await?;
    assert!(cards.is_empty(), "{cards:?}");
    Ok(())
}
