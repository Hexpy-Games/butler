#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]

use crate::canon_link::{setup, setup_at, stub::Script};
use crate::canon_plan_run::fixture::plan;
use butler_e2e::e2e::{HarnessError, gateway::turn_state, scenario::Scenario};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
mod requires_e2e_fixtures;

const QUESTION: &str = "What does this mean?";
const F1: &str = "Summarize the result.";

fn pause(db: &Connection, chat: &str) -> rusqlite::Result<Option<Vec<String>>> {
    let mut statement = db.prepare("SELECT * FROM session_queue_pauses WHERE chat_id=?1")?;
    let columns = statement.column_count();
    statement
        .query_row([chat], |r| (0..columns).map(|i| r.get(i)).collect())
        .optional()
}

async fn wait_row(
    db: &Connection,
    chat: &str,
    predicate: &str,
) -> Result<(String, Option<String>), HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(row) = db
            .query_row(
                &format!("SELECT id,turn_id FROM session_queued_messages WHERE chat_id=?1 AND {predicate}"),
                [chat],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
        {
            return Ok(row);
        }
        assert!(
            Instant::now() < deadline,
            "missing queue row for {predicate}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn stop(s: &Scenario, chat: &str, turn: &str) -> Result<(), HarnessError> {
    let r =
        s.gw.post(&format!("/turns/{turn}/cancel"), json!({}))
            .await?;
    assert_eq!(r.status, 202, "{}", r.text);
    s.gw.wait_terminal(chat, turn, Duration::from_secs(30))
        .await?;
    Ok(())
}

async fn t1(s: &Scenario, script: &Script, chat: &str) -> Result<String, HarnessError> {
    script.hold_report.store(true, Ordering::SeqCst);
    let turn = s.gw.say_turn(chat, QUESTION).await?;
    script.wait_reporting().await;
    Ok(turn)
}

#[tokio::test]
async fn step_after_stop_waits_for_the_user() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut s, script, server, first, chat) = setup("STOP-ORIGIN-STEP", false, false).await?;
    script.release();
    let turn = t1(&s, &script, &chat).await?;
    stop(&s, &chat, &turn).await?;
    script.finish_report();
    let r =
        s.gw.post(
            &format!("/sessions/{chat}/canon/queue"),
            json!({"op":"start_now","epic_id":first}),
        )
        .await?;
    assert_eq!(r.status, 200, "{}", r.text);
    let db = Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
    let (row, _) = wait_row(&db, &chat, "text LIKE 'canon:epic/%'").await?;
    for restart in [false, true] {
        if restart {
            s.restart().await?;
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
        let state: String = db.query_row(
            "SELECT state FROM session_queued_messages WHERE id=?1",
            [&row],
            |r| r.get(0),
        )?;
        assert_eq!(state, "queued");
        assert!(pause(&db, &chat)?.is_some());
        assert_eq!(s.gw.turns(&chat).await?.len(), 1);
    }
    let reply = s.gw.say_turn(&chat, QUESTION).await?;
    s.gw.wait_terminal(&chat, &reply, Duration::from_secs(30))
        .await?;
    let (_, step) = wait_row(&db, &chat, &format!("id='{row}' AND turn_id IS NOT NULL")).await?;
    s.gw.wait_terminal(&chat, &step.unwrap(), Duration::from_secs(30))
        .await?;
    let turns = s.gw.turns(&chat).await?;
    assert_eq!(turns.len(), 3);
    for turn in turns.iter().filter(|t| t["id"] != turn) {
        assert_eq!(turn_state(turn), "delivered", "{turn}");
    }
    assert!(pause(&db, &chat)?.is_none());
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn result_after_stop_waits_for_the_user() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server, first, chat) = setup("STOP-ORIGIN-RESULT", false, false).await?;
    let (plan_id, _) = plan(&s, &script, &first).await?;
    script.delegate.store(true, Ordering::SeqCst);
    let r =
        s.gw.post(
            &format!("/sessions/{chat}/canon/queue"),
            json!({"op":"plan_run","plan_id":plan_id}),
        )
        .await?;
    assert_eq!(r.status, 200, "{}", r.text);
    script.wait_held().await;
    let turns = s.gw.turns(&chat).await?;
    s.gw.wait_terminal(
        &chat,
        turns[0]["id"].as_str().unwrap(),
        Duration::from_secs(30),
    )
    .await?;
    let turn = t1(&s, &script, &chat).await?;
    stop(&s, &chat, &turn).await?;
    script.finish_report();
    script.release();
    let db = Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
    let (row, _) = wait_row(
        &db,
        &chat,
        "json_type(control_resolution_json,'$.subsession_result')='object'",
    )
    .await?;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let state: String = db.query_row(
        "SELECT state FROM session_queued_messages WHERE id=?1",
        [&row],
        |r| r.get(0),
    )?;
    assert_eq!(state, "queued");
    assert!(pause(&db, &chat)?.is_some());
    s.gw.say_turn(&chat, QUESTION).await?;
    let (_, result) = wait_row(&db, &chat, &format!("id='{row}' AND turn_id IS NOT NULL")).await?;
    let result = result.unwrap();
    assert!(
        s.gw.turns(&chat)
            .await?
            .iter()
            .any(|turn| turn["id"] == result)
    );
    s.gw.wait_terminal(&chat, &result, Duration::from_secs(30))
        .await?;
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn user_clicks_resume() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    {
        let (s, script, server, _, chat) = setup("STOP-ORIGIN-PLAN-DECISION", false, false).await?;
        let turn = s.gw.say_turn(&chat, QUESTION).await?;
        s.gw.wait_terminal(&chat, &turn, Duration::from_secs(30))
            .await?;
        let db = Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
        let ledger: String = db.query_row(
            "SELECT p.ledger_project_id FROM projects p JOIN chats c ON p.id=c.project_id WHERE c.id=?1",
            [&chat],
            |r| r.get(0),
        )?;
        let dir = s
            .sandbox
            .data
            .join("project-ledger/projects")
            .join(ledger)
            .join("plans");
        std::fs::create_dir_all(&dir)?;
        std::fs::write(
            dir.join("plan-repro.md"),
            r#"---
schema: "project-ledger.plan.v1"
kind: "plan"
id: "PLAN-REPRO"
title: "Repro plan"
status: "draft"
createdAt: "2026-12-01T00:00:00.000Z"
updatedAt: "2026-12-01T00:00:00.000Z"
---

# Plan

Do the thing.
"#,
        )?;
        db.execute(
            "UPDATE messages SET plan_json=?1 WHERE id=(SELECT id FROM messages WHERE chat_id=?2 AND role='assistant' ORDER BY rowid DESC LIMIT 1)",
            params![json!({"kind":"plan","id":"PLAN-REPRO","title":"Repro plan","status":"draft","body":"# Plan\n\nDo the thing."}).to_string(), chat],
        )?;
        let turn = t1(&s, &script, &chat).await?;
        stop(&s, &chat, &turn).await?;
        script.finish_report();
        let r =
            s.gw.post(
                &format!("/sessions/{chat}/plan-decisions/PLAN-REPRO"),
                json!({"action":"instruct","instruction":"Change step two"}),
            )
            .await?;
        assert_eq!(r.status, 200, "{}", r.text);
        assert!(pause(&db, &chat)?.is_none());
        s.finish().await?;
        server.abort();
    }
    {
        let (s, script, server, first, chat) = setup("STOP-ORIGIN-CONTINUE", false, false).await?;
        let (plan_id, epics) = plan(&s, &script, &first).await?;
        let path = format!("/sessions/{chat}/canon/queue");
        let r =
            s.gw.post(&path, json!({"op":"plan_run","plan_id":plan_id}))
                .await?;
        assert_eq!(r.status, 200, "{}", r.text);
        script.wait_held().await;
        let turns = s.gw.turns(&chat).await?;
        stop(&s, &chat, turns[0]["id"].as_str().unwrap()).await?;
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let view = s.gw.get(&path).await?;
            if view.data()["counts"]["failed"] == 1 {
                break;
            }
            assert!(Instant::now() < deadline, "{}", view.text);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        script.release();
        let r =
            s.gw.post(
                &format!("{path}/holds/{}", epics[0]),
                json!({"decision":"continue"}),
            )
            .await?;
        assert_eq!(r.status, 200, "{}", r.text);
        let db = Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
        let (_, id) = wait_row(
            &db,
            &chat,
            &format!("text='canon:epic/{}' AND turn_id IS NOT NULL", epics[1]),
        )
        .await?;
        assert!(
            s.gw.turns(&chat)
                .await?
                .iter()
                .any(|turn| turn["id"].as_str() == id.as_deref())
        );
        s.finish().await?;
        server.abort();
    }
    {
        let (s, script, server, first, chat) = setup("STOP-ORIGIN-EDIT", false, false).await?;
        script.release();
        let (plan_id, epics) = plan(&s, &script, &first).await?;
        let turn = t1(&s, &script, &chat).await?;
        let path = format!("/sessions/{chat}/canon/queue");
        let r =
            s.gw.post(&path, json!({"op":"plan_run","plan_id":plan_id}))
                .await?;
        assert_eq!(r.status, 200, "{}", r.text);
        stop(&s, &chat, &turn).await?;
        script.finish_report();
        let view = s.gw.get(&path).await?;
        let r = s.gw.post(&format!("{path}/edits"), json!({"op":"start_now","epic_id":epics[2],"expected_graph_revision":view.data()["graph_revision"]})).await?;
        assert_eq!(r.status, 200, "{}", r.text);
        let db = Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
        let (_, id) = wait_row(
            &db,
            &chat,
            &format!("text='canon:epic/{}' AND turn_id IS NOT NULL", epics[2]),
        )
        .await?;
        assert!(
            s.gw.turns(&chat)
                .await?
                .iter()
                .any(|turn| turn["id"].as_str() == id.as_deref())
        );
        assert!(pause(&db, &chat)?.is_none());
        s.finish().await?;
        server.abort();
    }
    {
        let (s, script, server, first, chat) = setup("STOP-ORIGIN-TAKE", false, false).await?;
        let (plan_id, epics) = plan(&s, &script, &first).await?;
        let path = format!("/sessions/{chat}/canon/queue");
        let r =
            s.gw.post(&path, json!({"op":"plan_run","plan_id":plan_id}))
                .await?;
        assert_eq!(r.status, 200, "{}", r.text);
        script.wait_held().await;
        let r =
            s.gw.post("/sessions", json!({"title":"Other","kind":"chat"}))
                .await?;
        assert_eq!(r.status, 201, "{}", r.text);
        let other = r.data()["session"]["id"].as_str().unwrap();
        let turns = s.gw.turns(&chat).await?;
        stop(&s, &chat, turns[0]["id"].as_str().unwrap()).await?;
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let view = s.gw.get(&path).await?;
            if view.data()["counts"]["failed"] == 1 {
                break;
            }
            assert!(Instant::now() < deadline, "{}", view.text);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        script.release();
        let turn = t1(&s, &script, other).await?;
        stop(&s, other, &turn).await?;
        script.finish_report();
        let db = Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
        let saved = pause(&db, &chat)?.unwrap();
        let r =
            s.gw.post(
                &format!("/sessions/{other}/canon/queue/take/{}", epics[2]),
                json!({}),
            )
            .await?;
        assert_eq!(r.status, 200, "{}", r.text);
        let (_, id) = wait_row(
            &db,
            other,
            &format!("text='canon:epic/{}' AND turn_id IS NOT NULL", epics[2]),
        )
        .await?;
        assert!(
            s.gw.turns(other)
                .await?
                .iter()
                .any(|turn| turn["id"].as_str() == id.as_deref())
        );
        assert!(pause(&db, other)?.is_none());
        assert_eq!(pause(&db, &chat)?, Some(saved));
        s.finish().await?;
        server.abort();
    }
    Ok(())
}

#[tokio::test]
async fn hold_card_posts_in_a_stopped_chat() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server, first, _) = setup_at(
        "STOP-ORIGIN-HOLD-CARD",
        false,
        false,
        Some("2026-10-27T12:00:00.000Z"),
    )
    .await?;
    let r =
        s.gw.post(
            "/sessions/general/canon/queue",
            json!({"op":"start_now","epic_id":first}),
        )
        .await?;
    assert_eq!(r.status, 200, "{}", r.text);
    script.wait_held().await;
    script.calls.lock().unwrap().insert(F1.into(), Vec::new());
    let r =
        s.gw.post("/session-queue", json!({"chat_id":"general","text":F1}))
            .await?;
    assert_eq!(r.status, 202, "{}", r.text);
    let turns = s.gw.turns("general").await?;
    stop(&s, "general", turns[0]["id"].as_str().unwrap()).await?;
    script.release();
    let db = Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let posted: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM app_initiated_messages WHERE chat_id='general' AND kind='canon_hold' AND state='posted')", [], |r| r.get(0))?;
        if posted {
            break;
        }
        assert!(Instant::now() < deadline, "hold card did not post");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let state: String = db.query_row(
        "SELECT state FROM session_queued_messages WHERE chat_id='general' AND text=?1",
        [F1],
        |r| r.get(0),
    )?;
    assert_eq!(state, "queued");
    assert!(pause(&db, "general")?.is_some());
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn hidden_step_does_not_block_send_now() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server, first, chat) = setup("STOP-ORIGIN-SEND-NOW", false, false).await?;
    script.release();
    let turn = t1(&s, &script, &chat).await?;
    let r =
        s.gw.post(
            &format!("/sessions/{chat}/canon/queue"),
            json!({"op":"start_now","epic_id":first}),
        )
        .await?;
    assert_eq!(r.status, 200, "{}", r.text);
    let db = Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
    wait_row(&db, &chat, "text LIKE 'canon:epic/%'").await?;
    script.calls.lock().unwrap().insert(F1.into(), Vec::new());
    let r =
        s.gw.post("/session-queue", json!({"chat_id":chat,"text":F1}))
            .await?;
    assert_eq!(r.status, 202, "{}", r.text);
    let id = r.data()["queued_messages"][0]["id"].as_str().unwrap();
    let r =
        s.gw.post(&format!("/session-queue/{id}/send-now"), json!({}))
            .await?;
    assert_eq!(r.status, 200, "{}", r.text);
    let cancelled =
        s.gw.wait_terminal(&chat, &turn, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&cancelled), "cancelled");
    script.finish_report();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let turns = s.gw.turns(&chat).await?;
        if turns.len() == 3 {
            for sent in turns.iter().filter(|t| t["id"] != turn) {
                let terminal = s
                    .gw
                    .wait_terminal(&chat, sent["id"].as_str().unwrap(), Duration::from_secs(30))
                    .await?;
                assert_eq!(turn_state(&terminal), "delivered", "{terminal}");
            }
            break;
        }
        assert!(
            Instant::now() < deadline,
            "step and follow-up did not both run"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    s.finish().await?;
    server.abort();
    Ok(())
}
