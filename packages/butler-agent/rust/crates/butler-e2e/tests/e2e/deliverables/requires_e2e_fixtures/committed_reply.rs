use super::*;
use butler_e2e::e2e::events::{event_turn_id, turn_event_kind};
use rusqlite::{OptionalExtension, params};

const A: &str = "Deliver the report.";
const B: &str = "Answer the follow-up.";
const FILE: &str = "Durable delivery";
const TIMEOUT: Duration = Duration::from_secs(30);

#[tokio::test]
async fn stop_at_commit_delivers_the_whole_reply() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut barrier, address) = DeliveryBarrier::start().await?;
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("DELIVERABLE-STOP-AT-COMMIT")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .env("BUTLER_TEST_PAUSE_ADDR", address);
    *script.prompt.lock().unwrap() = A.into();
    let mut answer = done();
    answer["content"][0]["text"] = json!("The whole answer of A.");
    *script.steps.lock().unwrap() = [deliver("report.md", "Report"), answer].into();
    std::fs::write(
        setup.sandbox.chat_folder("general")?.join("report.md"),
        FILE,
    )?;
    let s = setup.start().await?;
    let a = s.gw.say_turn("general", A).await?;
    let mut held = barrier.held().await;

    let client = format!("client-{}", uuid::Uuid::new_v4());
    let queued =
        s.gw.post(
            "/session-queue",
            json!({"chat_id":"general","text":B,"client_message_id":client}),
        )
        .await?;
    assert_eq!(queued.status, 202, "{}", queued.text);
    let cancel = s.gw.post(&format!("/turns/{a}/cancel"), json!({})).await?;
    assert_eq!(cancel.status, 202, "{}", cancel.text);

    let app = app_db(&s)?;
    poll(TIMEOUT, || {
        app.query_row(
            "SELECT state FROM app_turn_cancel_outbox WHERE turn_id=?1",
            [&a],
            |row| row.get::<_, String>(0),
        )
        .ok()
        .filter(|state| matches!(state.as_str(), "accepted" | "completed"))
    })
    .await
    .expect("Stop acknowledgement");
    let state = || {
        app.query_row("SELECT state FROM turns WHERE id=?1", [&a], |row| {
            row.get::<_, String>(0)
        })
        .unwrap()
    };
    assert_eq!(state(), "cancelling");
    let work = s.gw.get("/user-work").await?;
    assert_eq!(work.status, 200, "{}", work.text);
    assert_eq!(work.data()["active_turn_count"], 1);

    held.write_all(b"1").await?;
    poll(TIMEOUT, || (state() == "delivered").then_some(()))
        .await
        .expect("A delivered");
    assert!(!s.gw.events_since(0).await?.iter().any(|event| {
        event["type"] == "turn.state_changed"
            && event_turn_id(event) == Some(a.as_str())
            && (event["payload"]["state"] == "cancelled"
                || event["payload"]["turn"]["state"] == "cancelled")
    }));
    let messages = s.gw.messages("general").await?;
    let answers: Vec<_> = messages
        .iter()
        .filter(|message| message["turn_id"] == a && message["role"] == "assistant")
        .collect();
    assert_eq!(answers.len(), 1);
    let answer = answers[0];
    assert_eq!(answer["status"], "delivered");
    assert_eq!(answer["text"], "The whole answer of A.");
    let attachments = answer["attachments"].as_array().unwrap();
    assert_eq!(attachments.len(), 1, "{answer}");
    let file = s.gw.get(attachments[0]["url"].as_str().unwrap()).await?;
    assert_eq!(file.status, 200, "{}", file.text);
    assert_eq!(file.text, FILE);
    assert_eq!(
        app.query_row(
            "SELECT turn_id FROM session_queue_pauses WHERE chat_id='general'",
            [],
            |row| row.get::<_, String>(0),
        )?,
        a
    );
    assert_eq!(app.query_row(
        "SELECT state FROM session_queued_messages WHERE chat_id='general' AND client_message_id=?1",
        [&client], |row| row.get::<_, String>(0),
    )?, "queued");

    let client = format!("client-{}", uuid::Uuid::new_v4());
    let sent =
        s.gw.post(
            "/messages",
            json!({
                "chat_id":"general","text":"Answer the new message.","client_message_id":client
            }),
        )
        .await?;
    assert_eq!(sent.status, 202, "{}", sent.text);
    let text = poll(TIMEOUT, || {
        app.query_row(
            "SELECT m.text FROM session_queued_messages q JOIN messages m ON m.turn_id=q.turn_id WHERE q.chat_id='general' AND q.client_message_id=?1 AND m.role='assistant' AND m.status='delivered'",
            [&client], |row| row.get::<_, String>(0),
        ).optional().unwrap()
    }).await.expect("next input answered");
    assert_eq!(text, "Done.");
    drop(app);
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn crash_before_insert_delivers_before_the_queue() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    interruption_after_commit_delivers_before_the_queue("before", true).await
}

#[tokio::test]
async fn crash_after_insert_delivers_before_the_queue() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    interruption_after_commit_delivers_before_the_queue("after", true).await
}

#[tokio::test]
async fn stop_before_insert_delivers_before_the_queue() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    interruption_after_commit_delivers_before_the_queue("before", false).await
}

#[tokio::test]
async fn stop_after_insert_delivers_before_the_queue() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    interruption_after_commit_delivers_before_the_queue("after", false).await
}

async fn interruption_after_commit_delivers_before_the_queue(
    phase: &str,
    crash: bool,
) -> Result<(), HarnessError> {
    if !crash && !butler_platform::process_control::SIGNALS {
        return Ok(());
    }
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new(&format!("DELIVERABLE-COMMITTED-{phase}-{crash}"))?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .env("BUTLER_E2E_TIER", "stub")
        .env("BUTLER_E2E_HOLD_DELIVERY", phase);
    *script.prompt.lock().unwrap() = A.into();
    let mut answer = done();
    answer["content"][0]["text"] = json!("The whole answer of A.");
    *script.steps.lock().unwrap() = [deliver("report.md", "Report"), answer].into();
    std::fs::write(
        setup.sandbox.chat_folder("general")?.join("report.md"),
        FILE,
    )?;
    let mut s = setup.start().await?;
    let a = s.gw.say_turn("general", A).await?;
    let held = s.sandbox.data.join("e2e-delivery-held");
    poll(Duration::from_secs(20), || {
        (std::fs::read_to_string(&held).ok().as_deref() == Some(a.as_str())).then_some(())
    })
    .await
    .unwrap_or_else(|| panic!("delivery barrier missing\n{}", s.agent.logs()));
    let calls_for_a = || {
        script
            .requests
            .lock()
            .unwrap()
            .iter()
            .filter(|body| {
                butler_e2e::e2e::matching::key("/v1/responses", body, &Default::default())
                    .user_request
                    == A
            })
            .count()
    };
    let calls = calls_for_a();
    let client = format!("client-{}", uuid::Uuid::new_v4());
    let queued =
        s.gw.post(
            "/session-queue",
            json!({"chat_id":"general","text":B,"client_message_id":client}),
        )
        .await?;
    assert_eq!(queued.status, 202, "{}", queued.text);

    s.agent.launch.set_env("BUTLER_E2E_HOLD_DELIVERY", "");
    if crash {
        s.crash_and_restart().await?;
    } else {
        butler_platform::instance::request_stop(s.agent.pid().unwrap()).unwrap();
        poll(TIMEOUT, || {
            s.agent
                .logs()
                .contains("phase=stream_interrupt")
                .then_some(())
        })
        .await
        .expect("shutdown interrupted the stream");
        std::fs::write(s.sandbox.data.join("e2e-delivery-release"), b"1")?;
        poll(TIMEOUT, || (!s.agent.is_running()).then_some(()))
            .await
            .expect("orderly exit");
        assert!(s.agent.reap().unwrap().success());
        s.gw = s.agent.start_again().await?;
    }

    let app = app_db(&s)?;
    let b = poll(TIMEOUT, || {
        assert_ne!(app.query_row("SELECT state FROM turns WHERE id=?1", [&a], |row| row.get::<_, String>(0)).unwrap(), "failed");
        let row = app.query_row(
            "SELECT t.id,t.state FROM turns t JOIN session_queued_messages q ON q.turn_id=t.id WHERE q.chat_id='general' AND q.client_message_id=?1",
            [&client], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        ).optional().unwrap()?;
        (row.1 == "delivered").then_some(row.0)
    }).await.expect("B delivered");
    let events = s.gw.events_since(0).await?;
    assert!(!events.iter().any(|event| {
        event_turn_id(event) == Some(a.as_str())
            && (event["type"] == "turn.failed" || turn_event_kind(event) == Some("turn.failed"))
    }));
    let completed = |turn: &str| {
        events
            .iter()
            .position(|event| {
                event_turn_id(event) == Some(turn)
                    && turn_event_kind(event) == Some("turn.completed")
            })
            .unwrap()
    };
    assert!(completed(&a) < completed(&b));
    let messages = s.gw.messages("general").await?;
    let answers: Vec<_> = messages
        .iter()
        .filter(|message| message["turn_id"] == a && message["role"] == "assistant")
        .collect();
    assert_eq!(answers.len(), 1);
    let answer = answers[0];
    assert_eq!(answer["status"], "delivered");
    assert_eq!(answer["text"], "The whole answer of A.");
    let file =
        s.gw.get(answer["attachments"][0]["url"].as_str().unwrap())
            .await?;
    assert_eq!(file.status, 200, "{}", file.text);
    assert_eq!(file.text, FILE);
    assert_eq!(calls_for_a(), calls);
    assert_eq!(
        engine_db(&s)?.query_row(
            "SELECT semantic_state FROM btcc_turns WHERE turn_id=?1",
            params![a],
            |row| row.get::<_, String>(0),
        )?,
        "delivered"
    );
    drop(app);
    let clear =
        s.gw.post("/sessions/general/clear", json!({"title":"Completed"}))
            .await?;
    assert_eq!(clear.status, 200, "{}", clear.text);
    s.finish().await?;
    server.abort();
    Ok(())
}
