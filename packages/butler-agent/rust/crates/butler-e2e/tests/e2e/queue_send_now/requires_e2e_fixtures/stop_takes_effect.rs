//! An accepted Stop cuts the turn before its queued record ends it.
use super::*;

async fn wait_only_stop_open(s: &Scenario) -> Result<(), HarnessError> {
    let inbound = s.sandbox.data.join("runtime/inbound-events");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let mut open = 0;
        for state in ["pending", "processing"] {
            for entry in std::fs::read_dir(inbound.join(state))? {
                if entry?.path().extension().is_some_and(|kind| kind == "json") {
                    open += 1;
                }
            }
        }
        if open == 1 {
            return Ok(());
        }
        assert!(
            Instant::now() < deadline,
            "open inbound records: {open}\n{}",
            s.agent.logs()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn stop(s: &Scenario, turn: &str) -> Result<(), HarnessError> {
    let reply =
        s.gw.post(&format!("/turns/{turn}/cancel"), json!({}))
            .await?;
    assert_eq!(reply.status, 202, "{}", reply.text);
    Ok(())
}

async fn ends_stopped(s: &Scenario, turn: &str) -> Result<(), HarnessError> {
    let ended =
        s.gw.wait_terminal("general", turn, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&ended), "cancelled", "{ended}");
    let reply = s.gw.get("/session-queue?chat_id=general").await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    assert_eq!(reply.data()["paused"], true, "{}", reply.text);
    let queued = reply.data()["queued_messages"].as_array().unwrap();
    assert_eq!(queued.len(), 1, "{}", reply.text);
    assert_eq!(queued[0]["text"], CORRECTION);
    assert_eq!(queued[0]["state"], "queued");
    Ok(())
}

#[tokio::test]
async fn an_accepted_stop_cuts_the_turn_before_its_record_runs() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut stub, setup) = Stub::setup().await?;
    let (mut barrier, address) = Barrier::start("stop_persist").await;
    let s = setup.env("BUTLER_TEST_PAUSE_ADDR", address).start().await?;
    stub.attach(&s)?;
    let running = s.gw.say_turn("general", ORIGINAL).await?;
    let held = stub.next().await;
    queue(&s, CORRECTION).await?;
    stop(&s, &running).await?;
    held.command();
    let mut cancelling = barrier.held().await;
    wait_only_stop_open(&s).await?;
    let turn = s.gw.turn("general", &running).await?.unwrap();
    assert_eq!(turn_state(&turn), "cancelling", "{turn}");
    stub.assert_quiet();
    cancelling.write_all(b"1").await?;
    ends_stopped(&s, &running).await?;
    let conversation =
        rusqlite::Connection::open(s.sandbox.data.join("runtime/conversation-store.sqlite"))?;
    let status: String = conversation.query_row(
        "SELECT status FROM conversation_turns WHERE id=?1",
        [&running],
        |row| row.get(0),
    )?;
    assert_eq!(status, "aborted");
    stub.assert_quiet();
    s.finish().await
}

#[tokio::test]
async fn a_stop_before_the_tool_starts_keeps_it_from_running() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut stub, setup) = Stub::setup().await?;
    let (mut barrier, address) = Barrier::start("tool_start").await;
    let s = setup.env("BUTLER_TEST_PAUSE_ADDR", address).start().await?;
    stub.attach(&s)?;
    let running = s.gw.say_turn("general", ORIGINAL).await?;
    stub.next().await.todo();
    let mut starting = barrier.held().await;
    queue(&s, CORRECTION).await?;
    stop(&s, &running).await?;
    starting.write_all(b"1").await?;
    ends_stopped(&s, &running).await?;
    let todos = s.sandbox.data.join("todos");
    if todos.exists() {
        assert_eq!(std::fs::read_dir(&todos)?.count(), 0);
    }
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let calls = db
        .prepare("SELECT status FROM btcc_guided_tool_calls WHERE turn_id=?1")?
        .query_map([&running], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?;
    assert_eq!(calls, ["cancelled"]);
    stub.assert_quiet();
    s.finish().await
}

#[tokio::test]
async fn a_stop_before_a_restart_keeps_the_turn_from_starting() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut stub, setup) = Stub::setup().await?;
    let mut s = setup
        .env("BUTLER_E2E_TIER", "stub")
        .env("BUTLER_E2E_HOLD_QUEUE_CLAIMS", "1")
        .start()
        .await?;
    stub.attach(&s)?;
    let running = s.gw.say_turn("general", ORIGINAL).await?;
    let claims_held = s.sandbox.data.join("e2e-queue-claims-held");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !claims_held.exists() {
        assert!(
            Instant::now() < deadline,
            "queue claims were never held\n{}",
            s.agent.logs()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    queue(&s, CORRECTION).await?;
    stop(&s, &running).await?;
    let btcc_path = s.sandbox.data.join("agent-runtime/btcc.sqlite");
    let db = rusqlite::Connection::open(&btcc_path)?;
    db.execute_batch(STOP_WRITE_FAULT)?;
    drop(db);
    s.agent.launch.remove_env("BUTLER_E2E_HOLD_QUEUE_CLAIMS");
    s.crash_and_restart().await?;
    wait_only_stop_open(&s).await?;
    let turn = s.gw.turn("general", &running).await?.unwrap();
    assert_eq!(turn_state(&turn), "cancelling", "{turn}");
    stub.assert_quiet();
    rusqlite::Connection::open(&btcc_path)?.execute_batch("DROP TRIGGER e2e_stop_write_fault")?;
    ends_stopped(&s, &running).await?;
    stub.assert_quiet();
    s.finish().await
}

#[tokio::test]
async fn a_stop_is_recorded_while_every_slot_is_busy() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut stub, setup) = Stub::setup().await?;
    let s = setup.start().await?;
    stub.attach(&s)?;
    let mut held = Vec::new();
    for _ in 0..5 {
        let reply = s.gw.post("/sessions", json!({"kind":"chat"})).await?;
        assert_eq!(reply.status, 201, "{}", reply.text);
        let chat = reply.data()["session"]["id"].as_str().unwrap().to_owned();
        s.gw.say_turn(&chat, ORIGINAL).await?;
        held.push(stub.next().await);
    }
    let running = s.gw.say_turn("general", ORIGINAL).await?;
    queue(&s, CORRECTION).await?;
    stop(&s, &running).await?;
    let btcc_db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let deadline = Instant::now() + Duration::from_secs(30);
    while stop_request_count(&btcc_db, &running)? != 1 {
        assert!(
            Instant::now() < deadline,
            "stop was not recorded\n{}",
            s.agent.logs()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    stub.assert_quiet();
    for request in held {
        request.answer();
    }
    ends_stopped(&s, &running).await?;
    stub.assert_quiet();
    s.finish().await
}
