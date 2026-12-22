//! Worker backup routes through the real gateway and a stub provider.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]

use crate::{
    feature_models::{FEATURE, MAIN, register},
    worker_cap::{closed, setup, started, workers},
};
use butler_e2e::e2e::HarnessError;
use serde_json::json;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    net::TcpListener,
    sync::{Notify, Semaphore},
    task::JoinHandle,
};

const ROUTE_EVENTS: &str = "SELECT e.event_type, e.model_ref FROM btcc_model_route_events e JOIN btcc_turns t ON t.turn_id=e.turn_id WHERE t.session_id=?1 AND e.event_type IN ('model.attempt.failed','model.fallback.selected') ORDER BY e.rowid";
const TURN_EVENTS: &str = "SELECT e.turn_id, e.event_type, e.model_ref FROM btcc_model_route_events e JOIN btcc_turns t ON t.turn_id=e.turn_id WHERE t.session_id=?1 AND e.event_type IN ('model.attempt.failed','model.fallback.selected') ORDER BY e.rowid";

struct Dead {
    connections: AtomicUsize,
    hold_next: AtomicBool,
    holding: Notify,
    release: Semaphore,
}

async fn dead_endpoint() -> Result<(String, Arc<Dead>, JoinHandle<()>), HarnessError> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    let dead = Arc::new(Dead {
        connections: AtomicUsize::new(0),
        hold_next: AtomicBool::new(false),
        holding: Notify::new(),
        release: Semaphore::new(0),
    });
    let endpoint = Arc::clone(&dead);
    let server = tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            endpoint.connections.fetch_add(1, Ordering::SeqCst);
            if endpoint.hold_next.swap(false, Ordering::SeqCst) {
                endpoint.holding.notify_one();
                let Ok(permit) = endpoint.release.acquire().await else {
                    break;
                };
                permit.forget();
            }
            drop(socket);
        }
    });
    Ok((url, dead, server))
}

#[tokio::test]
async fn wf_01_dead_worker_model_falls_back_to_butler_model() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, dead, dead_server) = dead_endpoint().await?;
    let (s, script, server) = setup("WF-01", 1).await?;
    register(&s).await?;
    let mut refs = Vec::new();
    for id in ["dead-a", "dead-s"] {
        let reply =
            s.gw.post(
                "/model-catalog/local-models",
                json!({
                    "provider_id": "local", "api_type": "openai_compatible", "platform": "custom",
                    "server_url": url, "model_id": id, "display_name": id,
                    "context_window_tokens": 131_072, "source": "manual"
                }),
            )
            .await?;
        assert_eq!(reply.status, 201, "{}", reply.text);
        refs.push(
            reply.data()["model"]["model_ref"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    let (dead_a, dead_s) = (refs[0].as_str(), refs[1].as_str());
    let mut profiles = s.gw.settings().await?["worker_profiles"].clone();
    profiles[0]["model"] = json!(dead_a);
    profiles[0]["fallback_model"] = json!("local/not-registered");
    s.patch_settings(json!({"worker_profiles": profiles}), "worker profile")
        .await?;
    let settings = s.gw.settings().await?;
    let profile = &settings["worker_profiles"][0];
    assert_eq!(profile["model"], dead_a);
    assert!(profile.get("fallback_model").is_none());

    s.patch_settings(
        json!({"model": dead_s, "model_fallback": {"enabled": true, "models": [FEATURE]}}),
        "Butler model",
    )
    .await?;
    let settings = s.gw.settings().await?;
    let profile = &settings["worker_profiles"][0];
    assert_eq!(profile["model"], dead_a);
    assert!(profile.get("fallback_model").is_none());
    assert_eq!(
        settings["model_fallback"],
        json!({"enabled": true, "models": [FEATURE]})
    );

    dead.connections.store(0, Ordering::SeqCst);
    let sent = Instant::now();
    s.gw.say("general", "Verify batch red").await?;
    let (elapsed, children) = tokio::join!(
        tokio::time::timeout(Duration::from_secs(30), async {
            while !script
                .requests
                .lock()
                .unwrap()
                .iter()
                .any(|(role, _)| role == "steward")
            {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            sent.elapsed()
        }),
        workers(&s, "general", 1),
    );
    let (steward, rows) = children?;
    started(&script, 1).await;
    s.patch_settings(
        json!({"model_fallback": {"enabled": true, "models": [MAIN]}}),
        "chat backup models",
    )
    .await?;
    script.release("red-0");
    let worker = rows[0]["session_id"].as_str().unwrap();
    closed(&s, worker).await?;
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let deadline = Instant::now() + Duration::from_secs(60);
    while !db.query_row("SELECT EXISTS(SELECT 1 FROM btcc_steward_results WHERE child_session_id=?1 AND status='success')", [&steward], |row| row.get::<_, bool>(0))? {
        assert!(Instant::now() < deadline, "Steward never reached success");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    {
        let requests = script.requests.lock().unwrap();
        let worker_requests: Vec<_> = requests
            .iter()
            .filter(|(role, _)| role == "worker")
            .collect();
        assert_ne!(worker_requests.len(), 0);
        assert!(
            worker_requests
                .iter()
                .all(|(_, body)| body["model"] == "gpt-6-luna")
        );
    }
    let events: Vec<(String, String)> = db
        .prepare(ROUTE_EVENTS)?
        .query_map([worker], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    eprintln!(
        "WF-01: {} connections, {elapsed:?} from send to the first observed Steward stub request",
        dead.connections.load(Ordering::SeqCst),
    );
    let mut expected = vec![("model.attempt.failed".into(), dead_a.to_owned()); 3];
    expected.push(("model.fallback.selected".into(), dead_s.into()));
    expected.extend(vec![("model.attempt.failed".into(), dead_s.to_owned()); 3]);
    expected.push(("model.fallback.selected".into(), FEATURE.into()));
    assert_eq!(events, expected);
    let events: Vec<(String, String, String)> = db
        .prepare(TURN_EVENTS)?
        .query_map([&steward], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })?
        .collect::<Result<_, _>>()?;
    let turns: Vec<_> = events.chunk_by(|a, b| a.0 == b.0).collect();
    assert_eq!(turns.len(), 2, "Steward route events: {events:?}");
    for (turn, backup) in turns.into_iter().zip([FEATURE, MAIN]) {
        let route: Vec<_> = turn
            .iter()
            .map(|(_, event, model)| (event.as_str(), model.as_str()))
            .collect();
        let mut expected = vec![("model.attempt.failed", dead_s); 3];
        expected.push(("model.fallback.selected", backup));
        assert_eq!(route, expected, "Steward route events: {events:?}");
    }
    {
        let requests = script.requests.lock().unwrap();
        for model in ["gpt-6-luna", "gpt-6-sol"] {
            assert!(
                requests
                    .iter()
                    .any(|(role, body)| role == "steward" && body["model"] == model),
                "No Steward stub request for {model}"
            );
        }
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let messages = s.gw.messages("general").await?;
        if messages.iter().any(|message| {
            message["initiated"]["kind"] == "work_result" && message["status"] == "delivered"
        }) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "No delivered work result: {messages:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    s.finish().await?;
    server.abort();
    dead_server.abort();
    Ok(())
}

#[tokio::test]
async fn wf_02_all_worker_models_fail_user_keeps_working() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, dead, dead_server) = dead_endpoint().await?;
    let (s, script, server) = setup("WF-02", 1).await?;
    register(&s).await?;
    let mut refs = Vec::new();
    for id in ["dead-a", "dead-c"] {
        let reply =
            s.gw.post(
                "/model-catalog/local-models",
                json!({
                    "provider_id": "local", "api_type": "openai_compatible", "platform": "custom",
                    "server_url": url, "model_id": id, "display_name": id,
                    "context_window_tokens": 131_072, "source": "manual"
                }),
            )
            .await?;
        assert_eq!(reply.status, 201, "{}", reply.text);
        refs.push(
            reply.data()["model"]["model_ref"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
    }
    let (dead_a, dead_c) = (refs[0].as_str(), refs[1].as_str());
    let mut profiles = s.gw.settings().await?["worker_profiles"].clone();
    profiles[0]["model"] = json!(dead_a);
    profiles[0]["fallback_model"] = json!(dead_c);
    s.patch_settings(json!({"worker_profiles": profiles}), "worker profile")
        .await?;
    assert_eq!(
        s.gw.settings().await?["worker_profiles"][0]["fallback_model"],
        dead_c
    );

    dead.hold_next.store(true, Ordering::SeqCst);
    s.gw.say("general", "Verify batch red").await?;
    tokio::time::timeout(Duration::from_secs(30), dead.holding.notified())
        .await
        .expect("Worker's first attempt did not reach the endpoint");
    assert_eq!(
        s.turn("general", "Reply with one word.").await?.1["state"],
        "delivered"
    );
    let chat = s.gw.post("/sessions", json!({"kind":"chat"})).await?;
    let chat = chat.data()["session"]["id"].as_str().unwrap();
    assert_eq!(
        s.turn(chat, "Reply with one word.").await?.1["state"],
        "delivered"
    );
    assert_eq!(
        s.gw.post(&format!("/sessions/{chat}/archive"), json!({}))
            .await?
            .status,
        200
    );
    dead.release.add_permits(1);

    let (steward, rows) = workers(&s, "general", 1).await?;
    let worker = rows[0]["session_id"].as_str().unwrap();
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    for (child, status) in [(worker, "failed"), (steward.as_str(), "success")] {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !db.query_row("SELECT EXISTS(SELECT 1 FROM btcc_steward_results WHERE child_session_id=?1 AND status=?2)", [child, status], |row| row.get::<_, bool>(0))? {
            assert!(Instant::now() < deadline, "Child {child} never reached {status}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    let events: Vec<(String, String)> = db
        .prepare(ROUTE_EVENTS)?
        .query_map([worker], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut expected = vec![("model.attempt.failed".into(), dead_a.to_owned()); 3];
    expected.push(("model.fallback.selected".into(), dead_c.into()));
    expected.extend(vec![("model.attempt.failed".into(), dead_c.to_owned()); 3]);
    assert_eq!(events, expected);
    let feedback = format!("failed models: {dead_a}, {dead_c}");
    assert!(
        script
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|(role, body)| { role == "steward" && body.to_string().contains(&feedback) })
    );

    // Logs are recorded while developer mode is off; reading them needs it on.
    s.gw.patch("/settings", json!({"diagnostics_enabled": true}))
        .await?;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let logs =
            s.gw.get("/logs?q=Model%20attempt%20failed&limit=1000")
                .await?;
        let rows = logs.data()["rows"].as_array().unwrap();
        if [dead_a, dead_c].iter().all(|model| {
            rows.iter().any(|row| {
                row["attrs"]["model"] == *model
                    && row["attrs"]["failure"] == "provider_network_error"
            })
        }) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Missing model failure logs: {}",
            logs.text
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let messages = s.gw.messages("general").await?;
        if messages.iter().any(|message| {
            message["initiated"]["kind"] == "work_result" && message["status"] == "delivered"
        }) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "No delivered work result: {messages:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!db.prepare(ROUTE_EVENTS)?.exists([&steward])?);
    s.finish().await?;
    server.abort();
    dead_server.abort();
    Ok(())
}
