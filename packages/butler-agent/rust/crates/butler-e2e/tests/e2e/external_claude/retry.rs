//! A turn retried after the agent stopped mid-turn still remembers what it had
//! read, for both loops.

use std::{
    collections::VecDeque,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{Json, Router, extract::State, response::IntoResponse, routing::post};
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    gateway::turn_state,
    scenario::{Access, Scenario, Setup},
};
use serde_json::{Value, json};

use super::answers::{questions, resolve_call};
use super::tools::{call, gone, setup};
use super::{finished, logged, start_claude};

const READ: &str = "outside words";
const ASKED: &str = "Keep the format open";
const MESSAGE: &str = "Write it, the full one";

fn web(query: &str) -> Value {
    call("web_search", &json!({ "query": query }))
}

pub(super) fn long_query() -> String {
    "x ".repeat(65)
}

/// Makes web search answer from the mock.
pub(super) fn mock_search(s: &Scenario) -> Result<(), HarnessError> {
    let path = s.sandbox.data.join("butler.config.json");
    let mut config: Value = serde_json::from_slice(&std::fs::read(&path)?)?;
    config["webSearch"] =
        json!({"provider":"mock", "readerBackend":"disabled", "planning":{"enabled":false}});
    std::fs::write(path, serde_json::to_vec(&config)?)?;
    Ok(())
}

/// Waits until `turn` has a finished call of `tool`.
pub(super) async fn ran(s: &Scenario, turn: &str, tool: &str) -> Result<(), HarnessError> {
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let deadline = Instant::now() + Duration::from_secs(20);
    while db.query_row(
        "SELECT count(*) FROM btcc_guided_tool_calls \
         WHERE turn_id=?1 AND tool_name=?2 AND status='completed'",
        [turn, tool],
        |row| row.get::<_, u64>(0),
    )? == 0
    {
        assert!(Instant::now() < deadline, "no finished {tool}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Ok(())
}

/// Waits for `turn` to reach one of `states`, as the process supervisor too.
pub(super) async fn reaches(
    s: &mut Scenario,
    turn: &str,
    states: &[&str],
) -> Result<Value, HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        s.supervise().await?;
        if let Ok(Some(value)) = s.gw.turn("general", turn).await
            && states.contains(&turn_state(&value))
        {
            return Ok(value);
        }
        assert!(Instant::now() < deadline, "{turn} never reached {states:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Kills the agent, lets the interrupted turn end failed, and retries it.
pub(super) async fn crash_and_retry(s: &mut Scenario, turn: &str) -> Result<(), HarnessError> {
    s.crash_and_restart().await?;
    let failed = reaches(s, turn, &["failed"]).await?;
    assert_eq!(failed["retryable"], true, "{failed}");
    let retry =
        s.gw.post(&format!("/turns/{turn}/retry"), json!({}))
            .await?;
    assert_eq!(retry.status, 202, "{}", retry.text);
    Ok(())
}

async fn open_count(s: &Scenario) -> Result<Value, HarnessError> {
    let asks = s.gw.get("/sessions/general/pending-asks").await?;
    Ok(asks.data()["open_count"].clone())
}

async fn open_ask_id(s: &Scenario) -> Result<Value, HarnessError> {
    let asks = s.gw.get("/sessions/general/pending-asks").await?;
    let id = asks.data()["asks"][0]["ask_id"].clone();
    assert!(id.is_string(), "{}", asks.text);
    Ok(id)
}

/// Claude's process of launch `index` has ended.
async fn ended(log_path: &Path, index: usize) -> Result<(), HarnessError> {
    gone(logged(log_path, "pid")?[index].parse().expect("claude pid")).await;
    Ok(())
}

/// A turn of `general` that settles an open question after it was retried;
/// `before` is what claude did before the agent stopped.
async fn claude_settles_after_retry(
    name: &str,
    before: Option<Value>,
) -> Result<(String, Value), HarnessError> {
    let ask = call(
        "ask_user",
        &json!({"wait": false, "questions": questions()}),
    );
    let opening = json!([ask, { "say": "asked" }]);
    let setup = setup(name, Access::AskExceptReads)?;
    std::fs::write(setup.sandbox.chat_folder("general")?.join("one.txt"), READ)?;
    let script_path = setup.sandbox.home.join("fake-claude-script.json");
    let release = setup.sandbox.home.join("release-claude");
    let (mut s, log_path) = start_claude(setup, json!([opening])).await?;
    finished(&s, ASKED).await?;
    let resolve = resolve_call(&open_ask_id(&s).await?);
    let read = before.is_some();
    let mut steps: Vec<Value> = before.into_iter().collect();
    steps.push(json!({ "wait_for": release }));
    let script = json!([opening, steps, [resolve, { "say": "done" }]]);
    std::fs::write(script_path, script.to_string())?;
    let turn = s.gw.say_turn("general", MESSAGE).await?;
    if read {
        ran(&s, &turn, "read_file").await?;
    } else {
        let deadline = Instant::now() + Duration::from_secs(20);
        while logged(&log_path, "pid")?.len() < 2 {
            assert!(Instant::now() < deadline, "claude did not start");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    crash_and_retry(&mut s, &turn).await?;
    reaches(&mut s, &turn, &["delivered"]).await?;
    std::fs::write(release, "")?;
    ended(&log_path, 1).await?;
    if read {
        assert_eq!(logged(&log_path, "argv_resume")?[2], "fake-session-1");
    }
    let result = logged(&log_path, "tool_result")?.pop().expect("a result");
    let open = open_count(&s).await?;
    s.finish().await?;
    Ok((result, open))
}

/// CLA-21: a retried turn that had read a file still cannot settle a question.
#[tokio::test]
async fn cla_21_retried_turn_keeps_the_read_mark() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let read = call("read_file", &json!({ "requests": [{ "path": "one.txt" }] }));
    let (result, open) = claude_settles_after_retry("CLA-21", Some(read)).await?;
    assert!(result.contains(r#""code":"untrusted_context""#), "{result}");
    assert_eq!(open, json!(1), "{result}");
    Ok(())
}

/// CLA-22: a retried turn that had read nothing still settles.
#[tokio::test]
async fn cla_22_retried_turn_that_read_nothing_settles() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (result, open) = claude_settles_after_retry("CLA-22", None).await?;
    assert!(result.contains(r#""state":"resolved_in_chat""#), "{result}");
    assert_eq!(open, json!(0), "{result}");
    Ok(())
}

/// The retried turn's long web search asks, because the turn had read the web.
async fn assert_taint_card(s: &mut Scenario, turn: &str) -> Result<(), HarnessError> {
    reaches(s, turn, &["waiting_for_form", "delivered"]).await?;
    let cards = s.gw.approval_requests("general").await?;
    assert_eq!(cards.len(), 1, "no card: {cards:?}");
    assert_eq!(cards[0]["reason"], "authority.taintReason", "{cards:?}");
    Ok(())
}

/// CLA-23: a retried turn that had searched the web still asks before a
/// data-bearing web request.
#[tokio::test]
async fn cla_23_retried_turn_keeps_the_web_mark() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("CLA-23", Access::Auto)?;
    let release = setup.sandbox.home.join("release-claude");
    let script = json!([
        [web("research"), { "wait_for": release }],
        [web(&long_query()), { "say": "searched" }]
    ]);
    let (mut s, log_path) = start_claude(setup, script).await?;
    mock_search(&s)?;
    let turn =
        s.gw.say_turn("general", "Research, then search again")
            .await?;
    ran(&s, &turn, "web_search").await?;
    crash_and_retry(&mut s, &turn).await?;
    assert_taint_card(&mut s, &turn).await?;
    std::fs::write(release, "")?;
    ended(&log_path, 0).await?;
    s.finish().await
}

/// A direct model: one scripted item per round, `None` never answers.
#[derive(Default)]
pub(super) struct Model {
    rounds: Mutex<VecDeque<Option<Value>>>,
    requests: Mutex<Vec<Value>>,
}

impl Model {
    /// Waits until every scripted round was asked for, the unanswered one too.
    pub(super) async fn drained(&self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !self.rounds.lock().expect("rounds").is_empty() {
            assert!(Instant::now() < deadline, "the model was not asked");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    pub(super) fn push(&self, rounds: impl IntoIterator<Item = Option<Value>>) {
        self.rounds.lock().expect("rounds").extend(rounds);
    }

    /// Everything the model was sent last.
    pub(super) fn last_request(&self) -> String {
        let requests = self.requests.lock().expect("requests");
        requests.last().expect("a request").to_string()
    }
}

async fn round(
    State(model): State<Arc<Model>>,
    Json(body): Json<Value>,
) -> axum::response::Response {
    model.requests.lock().expect("requests").push(body);
    let next = model.rounds.lock().expect("rounds").pop_front();
    let item = match next {
        Some(Some(item)) => item,
        Some(None) => std::future::pending().await,
        None => said("Done."),
    };
    let headers = [("content-type", "text/event-stream")];
    (headers, crate::token_cache_support::wire(&item)).into_response()
}

pub(super) fn said(text: &str) -> Value {
    json!({"type":"message","id":"msg_retry","role":"assistant","status":"completed",
        "content":[{"type":"output_text","text":text,"annotations":[]}]})
}

pub(super) fn invoke(name: &str, arguments: &Value) -> Value {
    json!({"type":"function_call","id":format!("fc_{name}"),"call_id":format!("call_{name}"),
        "name":name,"arguments":arguments.to_string(),"status":"completed"})
}

pub(super) async fn direct(
    name: &str,
    access: Access,
) -> Result<(Scenario, Arc<Model>, tokio::task::JoinHandle<()>), HarnessError> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}/v1", listener.local_addr()?);
    let model = Arc::new(Model::default());
    let router = Router::new()
        .route("/v1/responses", post(round))
        .with_state(model.clone());
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let setup = Setup::new(name)?
        .access(access)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", url)
        .env("BUTLER_E2E_HOLD_MEMORY_BOOTSTRAP", "1");
    std::fs::write(setup.sandbox.chat_folder("general")?.join("one.txt"), READ)?;
    Ok((setup.start().await?, model, server))
}

/// As [`claude_settles_after_retry`], with a direct model. Returns the request
/// that carried the result, and how many questions are open.
async fn model_settles_after_retry(
    name: &str,
    before: Option<Value>,
) -> Result<(String, Value), HarnessError> {
    let (mut s, model, server) = direct(name, Access::AskExceptReads).await?;
    let ask = json!({"wait": false, "questions": questions()});
    model.push([Some(invoke("ask_user", &ask)), Some(said("asked"))]);
    finished(&s, ASKED).await?;
    let id = open_ask_id(&s).await?;
    let read = before.is_some();
    model.push(before.map(Some));
    model.push([None]);
    let turn = s.gw.say_turn("general", MESSAGE).await?;
    if read {
        ran(&s, &turn, "read_file").await?;
    }
    model.drained().await;
    model.push([
        Some(invoke(
            "resolve_ask",
            &json!({"ask_id":id,"outcome":"answered","answer":"full","quote":"the full one"}),
        )),
        Some(said("done")),
    ]);
    crash_and_retry(&mut s, &turn).await?;
    reaches(&mut s, &turn, &["delivered"]).await?;
    let request = model.last_request();
    let open = open_count(&s).await?;
    server.abort();
    s.finish().await?;
    Ok((request, open))
}

/// RET-01: a direct model's retried turn is handed what the turn had read, so
/// it cannot settle a question either.
#[tokio::test]
async fn ret_01_retried_direct_turn_keeps_the_read_mark() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let read = invoke("read_file", &json!({ "requests": [{ "path": "one.txt" }] }));
    let (request, open) = model_settles_after_retry("RET-01", Some(read)).await?;
    assert!(
        request.contains("Previously recorded tool calls for this turn") && request.contains(READ),
        "{request}"
    );
    assert!(request.contains("untrusted_context"), "{request}");
    assert_eq!(open, json!(1), "{request}");
    Ok(())
}

/// RET-02: a direct model's retried turn that had read nothing still settles.
#[tokio::test]
async fn ret_02_retried_direct_turn_that_read_nothing_settles() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (request, open) = model_settles_after_retry("RET-02", None).await?;
    assert!(request.contains("resolved_in_chat"), "{request}");
    assert_eq!(open, json!(0), "{request}");
    Ok(())
}

/// RET-03: a direct model's retried turn that had searched the web still asks.
#[tokio::test]
async fn ret_03_retried_direct_turn_keeps_the_web_mark() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut s, model, server) = direct("RET-03", Access::Auto).await?;
    mock_search(&s)?;
    let search = |query: &str| Some(invoke("web_search", &json!({ "query": query })));
    model.push([search("research"), None]);
    let turn =
        s.gw.say_turn("general", "Research, then search again")
            .await?;
    ran(&s, &turn, "web_search").await?;
    model.drained().await;
    model.push([search(&long_query())]);
    crash_and_retry(&mut s, &turn).await?;
    assert_taint_card(&mut s, &turn).await?;
    server.abort();
    s.finish().await
}
