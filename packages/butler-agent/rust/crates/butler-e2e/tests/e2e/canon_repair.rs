//! Settings › 대화 오류 수정 closes a stuck Canon step without starting the next one.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
use crate::canon_plan_run::fixture::plan;
use butler_e2e::e2e::HarnessError;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const STEP_TURN: &str = "SELECT t.id,t.state FROM turns t JOIN app_initiated_messages i ON i.message_id=t.user_message_id \
     WHERE i.chat_id=?1 AND i.kind='canon_step' AND json_extract(i.payload_json,'$.epic_id')=?2";

fn step_turn(app: &Connection, chat: &str, epic: &str) -> Option<(String, String)> {
    app.query_row(STEP_TURN, [chat, epic], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .unwrap()
}

#[tokio::test]
async fn repair_does_not_start_the_next_canon_step() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut s, script, server, first, chat) =
        crate::canon_link::setup("CB-REPAIR", false, false).await?;
    let (plan, epics) = plan(&s, &script, &first).await?;
    let run =
        s.gw.post(
            &format!("/sessions/{chat}/canon/queue"),
            json!({"op":"plan_run","plan_id":plan}),
        )
        .await?;
    assert_eq!(run.status, 200, "{run:?}");
    script.wait_held().await;
    let app_path = s.sandbox.data.join("app-server/butler-client.sqlite");
    let (turn, _) = step_turn(&Connection::open(&app_path)?, &chat, &epics[0]).unwrap();
    s.agent.kill9()?;
    // Step 1's record settles while the process is down: startup finds nothing to recover.
    let root = s.sandbox.data.join("runtime/inbound-events");
    let path = std::fs::read_dir(root.join("processing"))?
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            let record: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
            record["envelope"]["routingHints"]["turnId"] == turn.as_str()
        })
        .expect("processing step record");
    std::fs::create_dir_all(root.join("processed"))?;
    std::fs::rename(
        &path,
        root.join("processed").join(path.file_name().unwrap()),
    )?;
    s.gw = s.agent.start_again().await?;
    let app = Connection::open(&app_path)?;
    app.busy_timeout(Duration::from_secs(10))?;
    let state = step_turn(&app, &chat, &epics[0]).unwrap().1;
    assert!(
        !["delivered", "cancelled", "failed", "runtime_fault"].contains(&state.as_str()),
        "precondition: step 1 is stuck, got {state}\n{}",
        s.agent.logs()
    );
    let repaired = s.gw.post("/sessions/repair", json!({})).await?;
    assert_eq!(repaired.status, 200, "{repaired:?}\n{}", s.agent.logs());
    assert_eq!(step_turn(&app, &chat, &epics[0]).unwrap().1, "failed");
    let canon = Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    canon.busy_timeout(Duration::from_secs(10))?;
    let hold: Option<String> = canon
        .query_row(
            "SELECT hold_reason FROM canon_session_queue WHERE epic_id=?1",
            [&epics[0]],
            |r| r.get(0),
        )
        .unwrap();
    assert!(hold.is_some(), "Canon holds step 1");
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        assert_eq!(
            step_turn(&app, &chat, &epics[1]),
            None,
            "the repair started the next step"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    script.release();
    s.finish().await?;
    server.abort();
    Ok(())
}
