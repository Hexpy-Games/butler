#![allow(clippy::unwrap_used, clippy::expect_used, reason = "E2E assertions")]

mod today;
mod work;

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{Json, Router, extract::OriginalUri, http::HeaderMap, routing::get};
use butler_e2e::e2e::{
    HarnessError,
    cassette::{Cassette, Chunk, ResponseRecord},
    events::LiveEvents,
    fixtures,
    gateway::{expect_status, turn_state},
    matching,
    provider::title_response,
    sanitize::Placeholders,
    scenario::{Access, Scenario, Setup},
};
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};

use crate::chats_initiated::support::clock;

const START: &str = "2026-10-05T07:00:00.000Z";
const MORNING: &str = "2026-10-05T08:00:00.000Z";
const WAIT: Duration = Duration::from_secs(30);
const APPROVAL: &str = "List the files in this directory: ";

async fn advance(address: &str, now: &str) -> Result<(), HarnessError> {
    clock(address, now).await?;
    clock(address, "wake").await
}

#[derive(Default)]
struct Weather {
    requests: Mutex<Vec<(String, String)>>,
    forecast: Mutex<Option<Value>>,
}

async fn setup(
    name: &str,
    now: &str,
    settings: Value,
    weather: Arc<Weather>,
    install_embedding: bool,
) -> Result<(Scenario, String), HarnessError> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let base = format!("http://{}", listener.local_addr()?);
    let router = Router::new().route(
        "/",
        get(move |OriginalUri(uri): OriginalUri, headers: HeaderMap| {
            let weather = weather.clone();
            async move {
                weather.requests.lock().unwrap().push((
                    uri.query().unwrap_or_default().into(),
                    headers["user-agent"].to_str().unwrap().into(),
                ));
                let forecast = weather.forecast.lock().unwrap().clone();
                match forecast {
                    Some(value) => Json(value),
                    None => std::future::pending().await,
                }
            }
        }),
    );
    // The test runtime owns the listener and its in-flight requests.
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

    let mut cassette = Cassette::load("TURN-01")?;
    cassette.exchanges.clear();
    let mut setup = Setup::new(name)?
        .access(Access::AskAlways)
        .stub_cassette(cassette)
        .env("TZ", "UTC")
        .env("BUTLER_E2E_APP_NOW", now)
        .env("BUTLER_WEATHER_URL", base);
    let address = setup.clock_control()?;
    crate::memory_fixture::initialize_empty(&setup.sandbox.data)?;
    if install_embedding {
        assert!(
            fixtures::embedding_assets(&setup.sandbox.data)?,
            "briefing recall requires embedding assets"
        );
    }
    let s = setup.start().await?;
    s.provider()?.set_chat_responder(reply);
    assert_eq!(s.gw.patch("/settings", settings).await?.status, 200);
    Ok((s, address))
}

fn reply(request: &Value) -> Option<ResponseRecord> {
    if let Some(prompt) = prompt(request) {
        let mut items = Vec::new();
        let data = data(&prompt);
        for section in data["sections"].as_array().unwrap() {
            for item in section["items"].as_array().unwrap() {
                if item["kind"] == "special_day"
                    && !item["facts"]["excerpt"]
                        .as_str()
                        .is_some_and(|excerpt| excerpt.contains("anniversary"))
                {
                    continue;
                }
                items.push(json!({"ref":item["ref"],"title":"Invented item title",
                    "text":if item["kind"] == "special_day" {"Workshop anniversary"} else {"Worth reviewing."}}));
            }
        }
        items.push(json!({"ref":"unknown-reference","title":"Invented item title","text":"Unknown item text"}));
        return Some(title_response(&json!({"summary":format!("Work briefing for {} at {}.", prompt["date"], prompt["time"]), "items":items}).to_string()));
    }
    let key = matching::key("/v1/responses", request, &Placeholders::default());
    if let Some(root) = key.user_request.strip_prefix(APPROVAL)
        && key.round.is_empty()
    {
        let item = json!({"type":"function_call","id":"fc_review","call_id":"call_review","name":"list_files",
            "arguments":json!({"root":root}).to_string(),"status":"completed"});
        return Some(ResponseRecord {
            status: 200,
            headers: vec![],
            chunks: vec![Chunk {
                delay_ms: 0,
                text: crate::token_cache_support::wire(&item),
            }],
        });
    }
    Some(title_response("The work is complete."))
}

fn prompt(request: &Value) -> Option<Value> {
    let task = crate::memory_scripts::task(request);
    task["data"]
        .as_str()
        .is_some_and(|data| data.starts_with("<briefing-data>"))
        .then_some(task)
}

fn data(prompt: &Value) -> Value {
    let raw = prompt["data"].as_str().unwrap();
    serde_json::from_str(
        raw.strip_prefix("<briefing-data>")
            .unwrap()
            .strip_suffix("</briefing-data>")
            .unwrap(),
    )
    .unwrap()
}

fn requests(s: &Scenario) -> Result<Vec<Value>, HarnessError> {
    Ok(s.provider()?
        .requests()
        .into_iter()
        .filter(|r| prompt(r).is_some())
        .collect())
}

fn app_db(s: &Scenario) -> Result<Connection, HarnessError> {
    Ok(Connection::open_with_flags(
        s.sandbox.data.join(butler_platform::data_paths::APP_DB),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?)
}

async fn slot(s: &Scenario, due: &str, state: &str, attempts: i64) -> Result<(), HarnessError> {
    let db = app_db(s)?;
    tokio::time::timeout(WAIT, async {
        loop {
            let reached: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM app_briefings WHERE due_at=?1 AND state=?2 AND attempts>=?3)",
                rusqlite::params![due, state, attempts], |row| row.get(0),
            )?;
            if reached {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.map_err(|_| HarnessError(format!("briefing {due} did not reach {state} with {attempts} attempts")) )?
}

async fn report(live: &LiveEvents, due: &str) -> Result<Value, HarnessError> {
    let event = live
        .wait_for(WAIT, |event| {
            let message = &event["payload"]["message"];
            event["type"] == "message.created"
                && message["initiated"]["kind"] == "briefing"
                && message["created_at"].as_str().is_some_and(|at| at >= due)
        })
        .await?;
    Ok(event["payload"]["message"].clone())
}

fn group<'a>(message: &'a Value, key: &str) -> &'a [Value] {
    message["answer_blocks"][0]["spec"]["blocks"][0]["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|group| group["key"] == key)
        .map_or(&[], |group| group["items"].as_array().unwrap().as_slice())
}

async fn chat(s: &Scenario, title: &str) -> Result<String, HarnessError> {
    let response =
        s.gw.post("/sessions", json!({"kind":"chat","title":title}))
            .await?;
    expect_status(&response, 201, "create chat")?;
    Ok(response.data()["session"]["id"].as_str().unwrap().into())
}

async fn approval(s: &Scenario, now: &str) -> Result<Value, HarnessError> {
    butler_e2e::e2e::fixtures::default_project_folder(s).await?;
    let root = s.sandbox.data.join("review");
    std::fs::create_dir_all(&root)?;
    let chat = chat(s, "Review files").await?;
    let id =
        s.gw.say_turn(&chat, &format!("{APPROVAL}{}", root.display()))
            .await?;
    let turn =
        s.gw.wait_turn(
            &chat,
            &id,
            &["waiting_for_form", "failed", "delivered"],
            WAIT,
        )
        .await?;
    assert_eq!(turn_state(&turn), "waiting_for_form", "{turn}");
    let response = s.gw.get("/pending-asks").await?;
    expect_status(&response, 200, "read pending approval")?;
    let approval = response.data()["asks"][0].clone();
    assert_eq!(approval["kind"], "approval");
    let request_ref = approval["ask_id"]
        .as_str()
        .unwrap()
        .strip_prefix("approval:")
        .unwrap();
    let db = Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    assert_eq!(
        db.execute(
            "UPDATE btcc_authority_requests SET created_at=?1 WHERE request_ref=?2",
            [now, request_ref],
        )?,
        1
    );
    Ok(approval)
}

#[tokio::test]
async fn briefing_several_times_a_day() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let times = ["08:00", "13:00", "23:00"];
    let (s, address) = setup("BRIEFING-SEVERAL-TIMES", START, json!({
        "timezone":"UTC","language":"en","briefing_times":times,"quiet_hours_start":"22:00","quiet_hours_end":"07:00"
    }), Arc::default(), false).await?;
    let live = LiveEvents::subscribe(&s.gw, 0).await?;
    let work_at = "2026-10-05T07:15:00.000Z";
    advance(&address, work_at).await?;
    let ask = approval(&s, work_at).await?;
    advance(&address, MORNING).await?;
    assert_ne!(
        group(&report(&live, MORNING).await?, "today"),
        [] as [Value; 0]
    );
    let count = requests(&s)?.len();
    let messages = s.gw.messages("general").await?.len();
    let midday = "2026-10-05T13:00:00.000Z";
    advance(&address, midday).await?;
    slot(&s, midday, "empty", 1).await?;
    assert_eq!(requests(&s)?.len(), count);
    assert_eq!(s.gw.messages("general").await?.len(), messages);

    advance(&address, "2026-10-05T14:00:00.000Z").await?;
    let chat = chat(&s, "Afternoon notes").await?;
    assert_eq!(
        turn_state(&s.turn(&chat, "Review the afternoon notes.").await?.1),
        "delivered"
    );
    let night = "2026-10-05T23:00:00.000Z";
    advance(&address, night).await?;
    let sent = report(&live, night).await?;
    assert_eq!(sent["initiated"]["quiet"], false);
    assert_eq!(group(&sent, "chats")[0]["ref"]["session_id"], chat);
    assert_eq!(group(&sent, "decide")[0]["ref"]["ask_id"], ask["ask_id"]);
    assert_eq!(group(&sent, "today"), [] as [Value; 0]);

    advance(&address, "2026-10-06T10:00:00.000Z").await?;
    slot(&s, "2026-10-06T08:00:00.000Z", "empty", 1).await?;
    let count = requests(&s)?.len();
    let messages = s.gw.messages("general").await?.len();
    expect_status(
        &s.gw
            .patch(
                "/settings",
                json!({"briefing_times":["08:00","09:00","13:00","23:00"]}),
            )
            .await?,
        200,
        "add past time",
    )?;
    expect_status(
        &s.gw
            .patch(
                "/settings",
                json!({"briefing_times":["08:00","09:00","11:00","13:00","23:00"]}),
            )
            .await?,
        200,
        "add upcoming time",
    )?;
    advance(&address, "2026-10-06T10:30:00.000Z").await?;
    assert_eq!(
        turn_state(&s.turn(&chat, "Review the new notes.").await?.1),
        "delivered"
    );
    s.provider()?.set_pacing(butler_e2e::e2e::provider::Pacing {
        cap_ms: 1500,
        ..Default::default()
    });
    s.provider()?.set_chat_responder(|request| {
        let mut response = reply(request)?;
        if matching::key("/v1/responses", request, &Placeholders::default()).user_request
            == "Finish the notes after the briefing."
        {
            response.chunks[3].delay_ms = 1500;
            response.chunks[4].delay_ms = 1500;
        }
        Some(response)
    });
    let late =
        s.gw.say_turn(&chat, "Finish the notes after the briefing.")
            .await?;
    live.wait_for(WAIT, |event| {
        let message = &event["payload"]["message"];
        event["type"] == "message.updated"
            && message["turn_id"] == late
            && message["status"] == "streaming"
    })
    .await?;
    let upcoming = "2026-10-06T11:00:00.000Z";
    advance(&address, upcoming).await?;
    assert_eq!(report(&live, upcoming).await?["created_at"], upcoming);
    assert_eq!(requests(&s)?.len(), count + 1);
    assert_eq!(s.gw.messages("general").await?.len(), messages + 1);

    advance(&address, "2026-10-06T11:01:00.000Z").await?;
    assert_eq!(
        turn_state(
            &live
                .wait_turn(&s.gw, &chat, &late, &["delivered"], WAIT)
                .await?
        ),
        "delivered"
    );
    let next = "2026-10-06T13:00:00.000Z";
    advance(&address, next).await?;
    let next = report(&live, next).await?;
    let chats = group(&next, "chats");
    assert_eq!(chats.len(), 1);
    assert_eq!(chats[0]["ref"]["session_id"], chat);
    assert_eq!(chats[0]["state"], "Done");

    for invalid in [
        json!(["08:00", "08:00"]),
        json!(
            (0..11)
                .map(|hour| format!("{hour:02}:00"))
                .collect::<Vec<_>>()
        ),
    ] {
        expect_status(
            &s.gw
                .patch("/settings", json!({"briefing_times":invalid}))
                .await?,
            400,
            "reject invalid times",
        )?;
    }
    s.finish().await
}

#[tokio::test]
async fn briefing_after_days_off() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let weather = Arc::<Weather>::default();
    let (mut s, address) = setup(
        "BRIEFING-DAYS-OFF",
        START,
        json!({
            "timezone":"UTC","briefing_times":["08:00","18:00"],"briefing_place":null,
            "quiet_hours_start":"22:00","quiet_hours_end":"07:00"
        }),
        weather.clone(),
        false,
    )
    .await?;
    advance(&address, "2026-10-05T07:15:00.000Z").await?;
    let chat = chat(&s, "Work before the break").await?;
    assert_eq!(
        turn_state(&s.turn(&chat, "Record the handover.").await?.1),
        "delivered"
    );
    s.agent.terminate().await?;
    s.agent
        .launch
        .set_env("BUTLER_E2E_APP_NOW", "2026-10-08T23:00:00.000Z");
    s.gw = s.agent.start_again().await?;
    let live = LiveEvents::subscribe(&s.gw, 0).await?;
    slot(&s, "2026-10-08T18:00:00.000Z", "pending", 0).await?;
    assert_eq!(s.gw.messages("general").await?, [] as [Value; 0]);
    assert_eq!(requests(&s)?, [] as [Value; 0]);
    let wake = "2026-10-09T07:00:00.000Z";
    advance(&address, wake).await?;
    let sent = report(&live, wake).await?;
    assert_eq!(group(&sent, "today")[0]["kind"], "place");
    assert_eq!(group(&sent, "chats")[0]["ref"]["session_id"], chat);
    let calls = requests(&s)?;
    assert_eq!(calls.len(), 1);
    assert_eq!(
        prompt(&calls[0]).unwrap()["period"],
        json!({"from":"2026-10-05 07:00:00","to":"2026-10-09 07:00:00"})
    );
    assert!(weather.requests.lock().unwrap().is_empty());

    for due in ["2026-10-09T08:00:00.000Z", "2026-10-10T08:00:00.000Z"] {
        advance(&address, due).await?;
        slot(&s, due, "empty", 1).await?;
        assert_eq!(requests(&s)?.len(), 1);
        assert_eq!(s.gw.messages("general").await?.len(), 1);
    }
    s.finish().await
}
