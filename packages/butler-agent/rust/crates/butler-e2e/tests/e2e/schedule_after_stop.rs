#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]

use crate::chats_initiated::support::{clock, create, runs};
use butler_e2e::e2e::{HarnessError, cassette::Cassette, scenario::Setup};
use serde_json::json;
use std::time::{Duration, Instant};

#[tokio::test]
async fn schedule_waits_and_run_now_resumes() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    for another in [false, true] {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let address = listener.local_addr()?.to_string();
        drop(listener);
        let mut cassette = Cassette::load("TURN-01")?;
        cassette.exchanges.clear();
        let setup = Setup::new("SCHEDULE-AFTER-STOP")?
            .stub_cassette(cassette)
            .env("TZ", "UTC")
            .env("BUTLER_MEMORY_SYNC_TRACE", "1")
            .env("BUTLER_E2E_APP_NOW", "2026-10-27T10:00:00.000Z")
            .env("BUTLER_E2E_APP_CLOCK_ADDRESS", &address)
            .env("BUTLER_E2E_SCHEDULER_INSTRUMENTATION", "1");
        crate::memory_fixture::initialize_empty(&setup.sandbox.data)?;
        let s = setup.start().await?;
        s.provider()?.set_chat_responder(|_| {
            Some(butler_e2e::e2e::provider::title_response(
                "Complete scheduled report.",
            ))
        });
        let reply = s.gw.patch("/settings", json!({"timezone":"UTC"})).await?;
        assert_eq!(reply.status, 200, "{}", reply.text);
        let chat = if another {
            let r =
                s.gw.post("/sessions", json!({"title":"Other","kind":"chat"}))
                    .await?;
            assert_eq!(r.status, 201, "{}", r.text);
            r.data()["session"]["id"].as_str().unwrap().to_owned()
        } else {
            "general".into()
        };
        let id = "schedule-after-stop";
        create(&s, id, &chat, "2026-10-27T10:30:00.000Z").await?;
        let text = "Wait for the report.";
        let gate = s.provider()?.hold_next_reply(text);
        let turn = s.gw.say_turn(&chat, text).await?;
        s.gw.wait_turn(
            &chat,
            &turn,
            &["thinking", "streaming"],
            Duration::from_secs(30),
        )
        .await?;
        let r =
            s.gw.post(&format!("/turns/{turn}/cancel"), json!({}))
                .await?;
        assert_eq!(r.status, 202, "{}", r.text);
        s.gw.wait_terminal(&chat, &turn, Duration::from_secs(30))
            .await?;
        gate.release();
        clock(&address, "2026-10-27T10:31:00.000Z").await?;
        let r = s.gw.post("/automations/dispatch-due", json!({})).await?;
        assert_eq!(r.status, 202, "{}", r.text);
        let queued = runs(&s, id).await?;
        assert_eq!(queued[0]["state"], "queued", "{chat}: {queued:?}");
        let queue = format!("/session-queue?session_id={chat}");
        assert_eq!(s.gw.get(&queue).await?.data()["paused"], true);
        let attempts = "/automations/_test/scheduler-dispatch-attempts";
        let before = s.gw.get(attempts).await?.data().as_u64().unwrap();
        tokio::time::sleep(Duration::from_secs(2)).await;
        let after = s.gw.get(attempts).await?.data().as_u64().unwrap();
        eprintln!(
            "{chat}: {} scheduler dispatch attempts in 2 s",
            after - before
        );
        assert!(after - before < 100);
        let run = format!("/automations/{id}/run");
        let r = s.gw.post(&run, json!({})).await?;
        assert_eq!(r.status, 202, "{}", r.text);
        assert_eq!(r.data()["run"]["state"], "queued");
        assert_eq!(s.gw.get(&queue).await?.data()["paused"], true);
        let r = s.gw.post(&run, json!({"origin":"user"})).await?;
        assert_eq!(r.status, 202, "{}", r.text);
        assert_eq!(s.gw.get(&queue).await?.data()["paused"], false);
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let rows = runs(&s, id).await?;
            if rows.iter().all(|r| r["state"] == "succeeded") {
                break;
            }
            assert!(Instant::now() < deadline, "{chat}: {rows:?}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        s.finish().await?;
    }
    Ok(())
}
