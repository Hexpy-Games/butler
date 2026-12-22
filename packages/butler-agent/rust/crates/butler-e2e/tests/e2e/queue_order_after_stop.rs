//! After a Stop the user's own messages run first, then the rows the App
//! posted; 지금 보내기 runs its message before a hidden step.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]

use crate::canon_link::{setup, stub::Script};
use butler_e2e::e2e::{HarnessError, gateway::turn_state, scenario::Scenario};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

const QUESTION: &str = "What does this mean?";
const F1: &str = "Summarize the result.";
const U: &str = "List the open points.";
const RESULT: &str = "The delegated check is done.";

fn db(s: &Scenario) -> Result<Connection, HarnessError> {
    Ok(Connection::open(
        s.sandbox.data.join("app-server/butler-client.sqlite"),
    )?)
}

/// T1: a user turn that keeps running until `finish_report`.
async fn t1(s: &Scenario, script: &Script, chat: &str) -> Result<String, HarnessError> {
    for text in [F1, U, RESULT] {
        script.calls.lock().unwrap().insert(text.into(), Vec::new());
    }
    script.hold_report.store(true, Ordering::SeqCst);
    let turn = s.gw.say_turn(chat, QUESTION).await?;
    script.wait_reporting().await;
    Ok(turn)
}

/// Queues `text` as the user and returns its row id.
async fn queue(s: &Scenario, chat: &str, text: &str) -> Result<String, HarnessError> {
    let r =
        s.gw.post("/session-queue", json!({"chat_id":chat,"text":text}))
            .await?;
    assert_eq!(r.status, 202, "{}", r.text);
    let rows = r.data()["queued_messages"].as_array().unwrap().clone();
    let row = rows.iter().find(|row| row["text"] == text).unwrap();
    Ok(row["id"].as_str().unwrap().to_owned())
}

/// Queues the first epic's step through the App's own route.
async fn step(s: &Scenario, chat: &str, epic: &str) -> Result<String, HarnessError> {
    let r =
        s.gw.post(
            &format!("/sessions/{chat}/canon/queue"),
            json!({"op":"start_now","epic_id":epic}),
        )
        .await?;
    assert_eq!(r.status, 200, "{}", r.text);
    wait_text(&db(s)?, chat, "text LIKE 'canon:epic/%'").await
}

async fn wait_text(db: &Connection, chat: &str, predicate: &str) -> Result<String, HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let sql =
            format!("SELECT text FROM session_queued_messages WHERE chat_id=?1 AND {predicate}");
        if let Some(text) = db.query_row(&sql, [chat], |r| r.get(0)).optional()? {
            return Ok(text);
        }
        assert!(Instant::now() < deadline, "missing queue row {predicate}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Texts of the rows whose turns started after `after`, in start order, once
/// `count` turns started and all of them ended.
async fn started_after(
    s: &Scenario,
    chat: &str,
    after: &str,
    count: usize,
) -> Result<Vec<String>, HarnessError> {
    let db = db(s)?;
    let deadline = Instant::now() + Duration::from_secs(60);
    let rows = loop {
        let rows = db
            .prepare(
                "SELECT q.text,t.id FROM session_queued_messages q JOIN turns t ON t.id=q.turn_id \
                 WHERE q.chat_id=?1 AND t.rowid>(SELECT rowid FROM turns WHERE id=?2) \
                 ORDER BY t.rowid",
            )?
            .query_map(params![chat, after], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        if rows.len() >= count {
            break rows;
        }
        assert!(Instant::now() < deadline, "started only {rows:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    for (_, turn) in &rows {
        s.gw.wait_terminal(chat, turn, Duration::from_secs(30))
            .await?;
    }
    Ok(rows.into_iter().map(|(text, _)| text).collect())
}

#[tokio::test]
async fn user_rows_run_first_after_a_stop() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server, first, chat) = setup("ORDER-AFTER-STOP", false, false).await?;
    script.release();
    let turn = t1(&s, &script, &chat).await?;
    queue(&s, &chat, F1).await?;
    let r =
        s.gw.post(&format!("/turns/{turn}/cancel"), json!({}))
            .await?;
    assert_eq!(r.status, 202, "{}", r.text);
    s.gw.wait_terminal(&chat, &turn, Duration::from_secs(30))
        .await?;
    script.finish_report();
    let step = step(&s, &chat, &first).await?;
    let hint: String = db(&s)?.query_row(
        "SELECT COALESCE(runtime_session_hint,'butler/app-'||id) FROM chats WHERE id=?1",
        [&chat],
        |row| row.get(0),
    )?;
    let r =
        s.gw.post(
            "/internal/subsession-result",
            json!({
                "relation_id": "relation-order", "result_id": "result-order",
                "safe_title": "Check", "parent_chat_id": chat, "parent_session_id": hint, "text": RESULT,
                "model_ref": s.model.model,
                "reasoning_effort": s.model.effort.clone().unwrap_or_else(|| "low".into()),
                "access_mode": "full_access",
            }),
        )
        .await?;
    assert_eq!(r.status, 202, "{}", r.text);
    let result = "json_type(control_resolution_json,'$.subsession_result')='object'";
    wait_text(&db(&s)?, &chat, result).await?;
    queue(&s, &chat, U).await?;
    let order = started_after(&s, &chat, &turn, 4).await?;
    assert_eq!(
        order,
        [F1, U, RESULT, step.as_str()],
        "the user's rows run first after a Stop"
    );
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn send_now_runs_before_a_hidden_step() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server, first, chat) = setup("ORDER-SEND-NOW", false, false).await?;
    script.release();
    let turn = t1(&s, &script, &chat).await?;
    let step = step(&s, &chat, &first).await?;
    let id = queue(&s, &chat, F1).await?;
    let r =
        s.gw.post(&format!("/session-queue/{id}/send-now"), json!({}))
            .await?;
    assert_eq!(r.status, 200, "{}", r.text);
    let cancelled =
        s.gw.wait_terminal(&chat, &turn, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&cancelled), "cancelled");
    script.finish_report();
    let order = started_after(&s, &chat, &turn, 2).await?;
    assert_eq!(
        order,
        [F1, step.as_str()],
        "지금 보내기 runs before the hidden step"
    );
    s.finish().await?;
    server.abort();
    Ok(())
}
