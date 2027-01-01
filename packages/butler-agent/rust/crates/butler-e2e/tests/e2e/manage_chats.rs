//! Butler lists and manages its own chats through its tools.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "E2E assertions"
)]
pub(crate) mod access;
mod actions;
mod deferred;
pub(crate) mod stub;
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    gateway::turn_state,
    scenario::{Access, Scenario, Setup},
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

async fn setup(name: &str, access: Access) -> Result<Scenario, HarnessError> {
    let s = Setup::new(name)?
        .access(access)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .start()
        .await?;
    s.provider()?.set_chat_responder(stub::respond);
    Ok(s)
}

/// The list only holds chats with messages, so the new chat gets one turn.
async fn chat(s: &Scenario, title: &str) -> Result<String, HarnessError> {
    let reply =
        s.gw.post("/sessions", json!({"title":title,"kind":"chat"}))
            .await?;
    assert_eq!(reply.status, 201, "{}", reply.text);
    let id: String = reply.data()["session"]["id"].as_str().unwrap().into();
    let (_, turn) = s.turn(&id, "Note the plan").await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    Ok(id)
}

pub(crate) async fn ask(
    s: &Scenario,
    chat: &str,
    id: &str,
    name: &str,
    arguments: Value,
) -> Result<Value, HarnessError> {
    let spec = json!({"id":id,"name":name,"arguments":arguments});
    let turn = s.gw.say_turn(chat, &format!("fixture-call:{spec}")).await?;
    s.gw.wait_turn(
        chat,
        &turn,
        &["waiting_for_form", "failed", "delivered"],
        Duration::from_secs(30),
    )
    .await
}

const MANAGE: &str = "manage_conversation_sessions";

async fn manage(
    s: &Scenario,
    chat: &str,
    id: &str,
    arguments: Value,
) -> Result<Value, HarnessError> {
    ask(s, chat, id, MANAGE, arguments).await
}

/// The per-chat results of the management call `id`.
fn results(s: &Scenario, id: &str) -> Value {
    stub::result(s, id)["output"]["results"].clone()
}

/// The App's row of a chat: the normal list, else the archived one.
async fn session(s: &Scenario, id: &str) -> Option<Value> {
    for path in ["/sessions", "/archives?limit=100"] {
        let reply = s.gw.get(path).await.expect("session list");
        assert_eq!(reply.status, 200, "{}", reply.text);
        let rows = reply.data()["sessions"].as_array().expect("session rows");
        if let Some(row) = rows.iter().find(|row| row["id"] == id) {
            return Some(row.clone());
        }
    }
    None
}

/// Polls until `probe` answers `Ok`; its `Err` is the state seen last.
pub(crate) async fn until<T>(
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

async fn list(s: &Scenario, id: &str, arguments: Value) -> Result<Value, HarnessError> {
    let turn = ask(s, "general", id, "list_conversation_sessions", arguments).await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    let result = stub::result(s, id);
    assert_eq!(result["ok"], true, "{result}");
    Ok(result["output"].clone())
}

/// New chats bind as `butler/app-<id>`.
fn row<'a>(listed: &'a Value, chat: &str) -> Option<&'a Value> {
    listed["sessions"].as_array()?.iter().find(|session| {
        session["external_session_id"]
            .as_str()
            .is_some_and(|id| id.ends_with(chat))
    })
}

#[tokio::test]
async fn ses_01_list_shows_title_kind_and_running_as_the_app_does() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("SES-01-LIST", Access::FullAccess).await?;
    let id = chat(&s, "First title").await?;
    let reply =
        s.gw.patch(
            &format!("/sessions/{id}"),
            json!({"title":"Quarterly notes"}),
        )
        .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    let listed = list(&s, "list", json!({"scope":"all_user_sessions"})).await?;
    let renamed = row(&listed, &id).unwrap_or_else(|| panic!("no row for {id}: {listed}"));
    assert_eq!(renamed["title"], "Quarterly notes", "{renamed}");
    assert_eq!(renamed["session_kind"], "chat", "{renamed}");
    assert_eq!(renamed["running"], false, "{renamed}");
    let general = row(&listed, "general").unwrap_or_else(|| panic!("no row for general: {listed}"));
    assert_eq!(general["title"], "General", "{general}");
    assert_eq!(general["running"], true, "{general}");
    s.finish().await
}

#[tokio::test]
async fn ses_01_archived_chat_leaves_the_default_list() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("SES-01-ARCHIVE", Access::FullAccess).await?;
    let id = chat(&s, "Old draft").await?;
    let reply =
        s.gw.patch(&format!("/sessions/{id}"), json!({"archived":true}))
            .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    let listed = list(&s, "list", json!({})).await?;
    assert_eq!(row(&listed, &id), None, "{listed}");
    let listed = list(&s, "list-archived", json!({"include_archived":true})).await?;
    let archived = row(&listed, &id).unwrap_or_else(|| panic!("no row for {id}: {listed}"));
    assert_eq!(archived["archived"], true, "{archived}");
    s.finish().await
}

#[tokio::test]
async fn ses_01_deleted_chat_is_gone() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("SES-01-DELETE", Access::FullAccess).await?;
    let id = chat(&s, "Finished errand").await?;
    let reply =
        s.gw.delete(&format!("/sessions/{id}?permanent=true"))
            .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    let listed = list(&s, "list", json!({"include_archived":true})).await?;
    assert_eq!(row(&listed, &id), None, "{listed}");
    s.finish().await
}
