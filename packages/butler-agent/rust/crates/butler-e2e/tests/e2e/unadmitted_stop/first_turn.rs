//! Stop of a new chat's first turn before ingress binds its session: BTCC
//! records the Stop by turn id and admits the turn already cancelled.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]

use std::time::{Duration, Instant};

use butler_e2e::e2e::HarnessError;
use butler_e2e::e2e::gateway::turn_state;
use butler_e2e::e2e::scenario::Setup;
use butler_platform::sqlite;
use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[tokio::test]
async fn stop_before_the_new_chat_is_bound_cancels_the_turn() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?.to_string();
    let (tx, mut held) = tokio::sync::mpsc::unbounded_channel();
    let barrier = tokio::spawn(async move {
        let mut sent = false;
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            let (point, turn) = line.trim().split_once('\t').unwrap();
            if !sent && point == "session_bind" {
                sent = true;
                tx.send((turn.to_owned(), reader.into_inner())).unwrap();
            } else {
                reader.write_all(b"1").await.unwrap();
            }
        }
    });
    let s = Setup::new("FIRST-TURN-STOP")?
        .cassette("TURN-01")
        .replay_only()
        .env("BUTLER_E2E_TIER", "stub")
        .env("BUTLER_TEST_PAUSE_ADDR", &address)
        .start()
        .await?;
    let created =
        s.gw.post("/sessions", json!({"title":"Other","kind":"chat"}))
            .await?;
    assert_eq!(created.status, 201, "{}", created.text);
    let chat = created.data()["session"]["id"].as_str().unwrap().to_owned();
    let turn =
        s.gw.say_turn(&chat, "Reply with exactly the word: stopped")
            .await?;
    let (paused, mut pause) = tokio::time::timeout(Duration::from_secs(30), held.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(paused, turn);
    let cancel =
        s.gw.post(&format!("/turns/{turn}/cancel"), json!({}))
            .await?;
    assert_eq!(cancel.status, 202, "{}", cancel.text);
    // The run record still waits before binding the new chat's session.
    let btcc = sqlite::open(s.sandbox.data.join("agent-runtime/btcc.sqlite")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let stopped: bool = btcc
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM btcc_stop_requests WHERE turn_id=?1)",
                [&turn],
                |row| row.get(0),
            )
            .unwrap();
        if stopped {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "BTCC never recorded the Stop\n{}",
            s.agent.logs()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    drop(btcc);
    pause.write_all(b"1").await?;
    let settled =
        s.gw.wait_terminal(&chat, &turn, Duration::from_secs(20))
            .await
            .unwrap_or_else(|error| panic!("{error}\n{}", s.agent.logs()));
    assert_eq!(turn_state(&settled), "cancelled", "{settled}");
    assert_eq!(
        s.provider()?.served(),
        0,
        "stopped turn reached the provider"
    );
    s.finish().await?;
    barrier.abort();
    Ok(())
}
