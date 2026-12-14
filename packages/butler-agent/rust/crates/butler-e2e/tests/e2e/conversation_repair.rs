//! Settings › 대화 오류 수정 closes dead work and starts nothing; archiving closes a chat's queue.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
use crate::delegate_followup::stub;
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    scenario::{Scenario, Setup},
};
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const NOW: &str = "2026-01-01T00:00:00.000Z";
const LEASE: &str = "2999-01-01T00:00:00.000Z";
const QUEUED_TEXT: &str = "Queued before the repair.";
const TERMINAL: [&str; 4] = ["delivered", "cancelled", "failed", "runtime_fault"];

async fn start(id: &str, url: &str) -> Result<Scenario, HarnessError> {
    Setup::new(id)?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .start()
        .await
}

fn app_db(s: &Scenario) -> Connection {
    let db = Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db
}

fn btcc_db(s: &Scenario) -> Connection {
    let db = Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    db
}

async fn repair(s: &Scenario) -> Result<Value, HarnessError> {
    let reply = s.gw.post("/sessions/repair", json!({})).await?;
    assert_eq!(reply.status, 200, "{reply:?}\n{}", s.agent.logs());
    Ok(reply.data().clone())
}

fn assert_zero(repaired: &Value) {
    for key in ["turns", "children", "queued", "queues"] {
        assert_eq!(repaired[key], 0, "{key}: {repaired}");
    }
}

/// Message ids and texts plus the turn count of one chat.
async fn snapshot(s: &Scenario, chat: &str) -> Result<(Vec<(Value, Value)>, usize), HarnessError> {
    let messages = s.gw.messages(chat).await?;
    let pairs = messages
        .iter()
        .map(|m| (m["id"].clone(), m["text"].clone()))
        .collect();
    Ok((pairs, s.gw.turns(chat).await?.len()))
}

fn assert_messages_kept(before: &[(Value, Value)], after: &[Value]) {
    for (id, text) in before {
        let kept = after.iter().find(|m| &m["id"] == id).expect("message kept");
        assert_eq!(&kept["text"], text, "message {id} changed");
    }
}

#[tokio::test]
async fn repair_closes_dead_turns_and_their_queue_without_running_anything()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, _script, server) = stub::start(false).await?;
    let s = start("REPAIR-TURNS", &url).await?;
    let (hello, _) = s.turn("general", "hello").await?;
    let (messages, turns) = snapshot(&s, "general").await?;
    seed_dead_turns(&s, &hello)?;
    let repaired = repair(&s).await?;
    assert_eq!(repaired["turns"], 3, "{repaired}");
    // The queued row and the held schedule run.
    assert_eq!(repaired["queued"], 2, "{repaired}");
    assert_eq!(repaired["queues"], 1, "{repaired}");
    let db = app_db(&s);
    for turn in ["repair-turn-a", "repair-turn-b", "repair-turn-c"] {
        let row: (String, Option<String>, i64) = db
            .query_row(
                "SELECT state,safe_error_code,retryable FROM turns WHERE id=?1",
                [turn],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(row, ("failed".into(), Some("turn_interrupted".into()), 1));
    }
    assert_queued_failed(&db);
    let paused: i64 = db
        .query_row(
            "SELECT count(*) FROM session_queue_pauses WHERE chat_id='general'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(paused, 0);
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(s.gw.turns("general").await?.len(), turns + 3);
    assert_queued_failed(&db);
    assert_messages_kept(&messages, &s.gw.messages("general").await?);
    assert_zero(&repair(&s).await?);
    drop(db);
    s.finish().await?;
    server.abort();
    Ok(())
}

fn assert_queued_failed(db: &Connection) {
    let run: (String, Option<String>) = db
        .query_row(
            "SELECT state,safe_error_code FROM app_automation_runs WHERE id='repair-run'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(run, ("failed".into(), Some("conversation_repaired".into())));
    let row: (String, Option<String>, String) = db
        .query_row(
            "SELECT state,safe_error_code,text FROM session_queued_messages WHERE id='repair-queued'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        row,
        (
            "failed".into(),
            Some("conversation_repaired".into()),
            QUEUED_TEXT.into()
        )
    );
}

/// A: thinking, B: waiting for a form, C: accepted with a live dispatch claim
/// whose native record is already processed.
fn seed_dead_turns(s: &Scenario, hello: &str) -> Result<(), HarnessError> {
    let db = app_db(s);
    let owner = format!("app-session-queue:{}:repair-e2e", s.agent.pid().unwrap());
    let processed = s.sandbox.data.join("runtime/inbound-events/processed");
    // The runtime session general's turns route to, as its own record carries it.
    let hint = std::fs::read_dir(&processed)?
        .map(|entry| {
            serde_json::from_slice::<Value>(&std::fs::read(entry.unwrap().path()).unwrap()).unwrap()
        })
        .find(|record| record["envelope"]["routingHints"]["turnId"] == hello)
        .expect("processed hello record")["envelope"]["routingHints"]["sessionId"]
        .clone();
    for (turn, state) in [
        ("repair-turn-a", "thinking"),
        ("repair-turn-b", "waiting_for_form"),
        ("repair-turn-c", "accepted"),
    ] {
        db.execute(
            "INSERT INTO turns(id,chat_id,state,safe_status_label,created_at,updated_at) VALUES (?1,'general',?2,'Working',?3,?3)",
            rusqlite::params![turn, state, NOW],
        )
        .unwrap();
    }
    db.execute(
        "INSERT INTO session_queued_messages(id,chat_id,text,controls_json,attachments_json,control_resolution_json,state,turn_id,claim_id,claim_owner,claimed_at,lease_expires_at,created_at,updated_at) \
         VALUES ('repair-queue-c','general','C','{}','[]','{}','dispatching','repair-turn-c','repair-claim-c',?1,?2,?3,?2,?2)",
        rusqlite::params![owner, NOW, LEASE],
    )
    .unwrap();
    db.execute(
        "INSERT INTO session_queued_messages(id,chat_id,text,controls_json,attachments_json,control_resolution_json,created_at,updated_at) \
         VALUES ('repair-queued','general',?1,'{}','[]','{}',?2,?2)",
        rusqlite::params![QUEUED_TEXT, NOW],
    )
    .unwrap();
    db.execute(
        "INSERT INTO session_queue_pauses(chat_id,turn_id,created_at) VALUES ('general','repair-turn-a',?1)",
        [NOW],
    )
    .unwrap();
    // A schedule run held behind the stuck chat.
    db.execute_batch(&format!(
        "INSERT INTO app_automations(id,title,prompt_body,target_kind,target_session_id,interval_seconds,access_mode,state,last_run_state,created_at,updated_at) \
         VALUES ('repair-schedule','Schedule','Check','general','general',3600,'read_only','paused','never_run','{NOW}','{NOW}'); \
         INSERT INTO app_automation_runs(id,automation_id,target_session_id,state,trigger,started_at) \
         VALUES ('repair-run','repair-schedule','general','queued','scheduled','{NOW}');"
    ))
    .unwrap();
    let record = json!({
        "version":1, "queueId":"idempotent-app_repair-c", "enqueuedAt":NOW, "attempts":1, "metadata":{},
        "envelope":{"eventId":"app:repair-c","transport":"app",
            "routingHints":{"sessionId":hint,"turnId":"repair-turn-c","appQueueClaimId":"repair-claim-c"}}
    });
    std::fs::write(
        processed.join("idempotent-app_repair-c.json"),
        serde_json::to_vec(&record).unwrap(),
    )?;
    Ok(())
}

#[tokio::test]
async fn repair_records_a_stuck_child_without_waking_the_parent() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    stuck_child("REPAIR-CHILD-DEAD", false).await?;
    // The second child runs in its own scenario: the stub holds only a child's first run.
    stuck_child("REPAIR-CHILD-ORPHAN", true).await
}

async fn held_child(
    s: &Scenario,
    script: &stub::Script,
    chat: &str,
) -> Result<Value, HarnessError> {
    s.turn(chat, stub::OWNER).await?;
    tokio::time::timeout(Duration::from_secs(20), script.held.notified())
        .await
        .unwrap_or_else(|_| panic!("child never held\n{}", s.agent.logs()));
    let view =
        s.gw.get(&format!("/session-view?session_id={chat}"))
            .await?;
    Ok(view.data()["steward_children"][0].clone())
}

async fn stuck_child(id: &str, orphan: bool) -> Result<(), HarnessError> {
    let (url, script, server) = stub::start(true).await?;
    let mut s = start(id, &url).await?;
    let child = held_child(&s, &script, "general").await?;
    let relation = child["relation"]["relation_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let child_turn: String = btcc_db(&s)
        .query_row(
            "SELECT child_turn_id FROM btcc_subsession_delegations WHERE relation_id=?1",
            [&relation],
            |r| r.get(0),
        )
        .unwrap();
    s.agent.kill9()?;
    move_child_record(&s, &child_turn)?;
    s.gw = s.agent.start_again().await?;
    let db = btcc_db(&s);
    let results: i64 = db
        .query_row(
            "SELECT count(*) FROM btcc_steward_results WHERE relation_id=?1",
            [&relation],
            |r| r.get(0),
        )
        .unwrap();
    let state: Option<String> = db
        .query_row(
            "SELECT semantic_state FROM btcc_turns WHERE turn_id=?1",
            [&child_turn],
            |r| r.get(0),
        )
        .optional()
        .unwrap();
    assert_eq!(
        (results, state.as_deref()),
        (0, Some("admitted")),
        "precondition\n{}",
        s.agent.logs()
    );
    let (messages, turns) = snapshot(&s, "general").await?;
    let requests = script.requests.lock().unwrap().len();
    if orphan {
        db.execute(
            "UPDATE btcc_session_relations SET parent_session_id='repair-gone-parent' WHERE relation_id=?1",
            [&relation],
        )
        .unwrap();
    }
    let repaired = repair(&s).await?;
    assert_eq!(repaired["children"], 1, "{repaired}\n{}", s.agent.logs());
    let result: (String, Option<String>) = db
        .query_row(
            "SELECT status,code FROM btcc_steward_results WHERE relation_id=?1",
            [&relation],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    if orphan {
        assert_eq!(result, ("cancelled".into(), None));
    } else {
        // A runtime failure code is stored as its result class.
        assert_eq!(
            result,
            ("failed".into(), Some("steward_execution_failed".into()))
        );
    }
    let outbox: String = db
        .query_row(
            "SELECT status FROM btcc_subsession_outbox WHERE relation_id=?1",
            [&relation],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(outbox, "delivered");
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(s.gw.turns("general").await?.len(), turns);
    let after = s.gw.messages("general").await?;
    assert_eq!(after.len(), messages.len(), "{after:?}");
    assert_messages_kept(&messages, &after);
    assert_eq!(
        script.requests.lock().unwrap().len(),
        requests,
        "a new model request ran"
    );
    assert_zero(&repair(&s).await?);
    drop(db);
    s.finish().await?;
    server.abort();
    Ok(())
}

/// The record of the crashed child turn is settled while the process is down,
/// so startup finds no live record and the child turn stays admitted.
fn move_child_record(s: &Scenario, child_turn: &str) -> Result<(), HarnessError> {
    let root = s.sandbox.data.join("runtime/inbound-events");
    let path = std::fs::read_dir(root.join("processing"))?
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            let record: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
            record["envelope"]["routingHints"]["turnId"] == child_turn
        })
        .expect("processing child record");
    std::fs::create_dir_all(root.join("processed"))?;
    std::fs::rename(
        &path,
        root.join("processed").join(path.file_name().unwrap()),
    )?;
    Ok(())
}

#[tokio::test]
async fn archive_starts_nothing() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start(true).await?;
    let s = start("REPAIR-ARCHIVE", &url).await?;
    let created =
        s.gw.post("/sessions", json!({"kind":"chat","title":"Archive"}))
            .await?;
    assert_eq!(created.status, 201, "{created:?}");
    let chat = created.data()["session"]["id"].as_str().unwrap().to_owned();
    let child = held_child(&s, &script, &chat).await?;
    let relation = child["relation"]["relation_id"]
        .as_str()
        .unwrap()
        .to_owned();
    // A running turn keeps the next message queued.
    s.gw.say_turn(&chat, stub::BUSY).await?;
    tokio::time::timeout(Duration::from_secs(20), script.busy.notified())
        .await
        .unwrap();
    let queued = s
        .gw
        .post(
            "/session-queue",
            json!({"chat_id":chat,"text":QUEUED_TEXT,"client_message_id":uuid::Uuid::new_v4().to_string()}),
        )
        .await?;
    assert_eq!(queued.status, 202, "{queued:?}");
    let archived =
        s.gw.post(&format!("/sessions/{chat}/archive"), json!({}))
            .await?;
    assert_eq!(archived.status, 200, "{archived:?}");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let turns = s.gw.turns(&chat).await?;
        let terminal = turns
            .iter()
            .all(|t| TERMINAL.contains(&t["state"].as_str().unwrap_or("")));
        let (state, paused) = held_queue(&s, &chat);
        if terminal && state == "queued" && paused {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "turns={turns:?} queued={state} paused={paused}\n{}",
            s.agent.logs()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let (messages, turns) = snapshot(&s, &chat).await?;
    script.release.notify_one();
    script.release_busy.notify_one();
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(s.gw.turns(&chat).await?.len(), turns);
    let after = s.gw.messages(&chat).await?;
    assert_eq!(after.len(), messages.len(), "{after:?}");
    assert_messages_kept(&messages, &after);
    let result: String = btcc_db(&s)
        .query_row(
            "SELECT status FROM btcc_steward_results WHERE relation_id=?1",
            [&relation],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(result, "cancelled");
    assert_eq!(held_queue(&s, &chat), ("queued".into(), true));
    // The archived chat's queue is held for the unarchive decision.
    assert_zero(&repair(&s).await?);
    assert_eq!(held_queue(&s, &chat), ("queued".into(), true));
    s.finish().await?;
    server.abort();
    Ok(())
}

/// The queued row's state and whether the chat's queue is paused.
fn held_queue(s: &Scenario, chat: &str) -> (String, bool) {
    let db = app_db(s);
    let state = db
        .query_row(
            "SELECT state FROM session_queued_messages WHERE chat_id=?1 AND text=?2",
            [chat, QUEUED_TEXT],
            |r| r.get(0),
        )
        .unwrap();
    let paused = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM session_queue_pauses WHERE chat_id=?1)",
            [chat],
            |r| r.get(0),
        )
        .unwrap();
    (state, paused)
}
