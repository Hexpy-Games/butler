use super::*;
use butler_e2e::e2e::scenario::Scenario;
use std::sync::atomic::Ordering;
use std::time::Duration;

async fn refused(s: &Scenario, chat: &str, epic: &str) -> Result<String, HarnessError> {
    let other = data(
        s.gw.post(
            "/sessions",
            json!({"title":"Another conversation","kind":"chat"}),
        )
        .await?,
        201,
    );
    let other = other["session"]["id"].as_str().unwrap();
    data(
        s.gw.post(
            &format!("/sessions/{other}/canon/queue/take/{epic}"),
            json!({}),
        )
        .await?,
        409,
    );
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let owner: String = db.query_row(
        "SELECT session_id FROM canon_session_queue WHERE epic_id=?1",
        [epic],
        |r| r.get(0),
    )?;
    assert_eq!(owner, butler_gateway::gateway::app_session_hint(chat));
    let cancellations: i64 =
        db.query_row("SELECT count(*) FROM canon_step_cancellations", [], |r| {
            r.get(0)
        })?;
    assert_eq!(cancellations, 0);
    Ok(other.to_owned())
}

#[tokio::test]
async fn take_refused_while_the_steps_steward_runs() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server, first, chat) =
        crate::canon_link::setup("CB-TAKE-DELEGATED", false, false).await?;
    let (plan, epics) = plan(&s, &script, &first).await?;
    script.delegate.store(true, Ordering::SeqCst);
    unfinished::run_plan(&s, &chat, &plan).await?;
    script.wait_held().await;
    let turn = first_turn(&s, &chat).await?;
    s.gw.wait_terminal(&chat, &turn, Duration::from_secs(30))
        .await?;
    let other = refused(&s, &chat, &epics[0]).await?;
    script.release();
    wait_done(&s, &chat, 3).await?;
    assert_eq!(s.gw.turns(&other).await?, [] as [serde_json::Value; 0]);
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn take_refused_while_a_replys_worker_runs() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server, first, chat) =
        crate::canon_link::setup("CB-TAKE-REPLY-WORKER", false, false).await?;
    let (plan, epics) = plan(&s, &script, &first).await?;
    script.quick.store(true, Ordering::SeqCst);
    script.release();
    unfinished::run_plan(&s, &chat, &plan).await?;
    let turn = first_turn(&s, &chat).await?;
    s.gw.wait_terminal(&chat, &turn, Duration::from_secs(30))
        .await?;
    unfinished::wait_card(&s, "pending").await?;
    script.quick.store(false, Ordering::SeqCst);
    script.delegate.store(true, Ordering::SeqCst);
    script.hold_workers_again();
    s.gw.say(&chat, &format!("Process canon:epic/{} now", epics[0]))
        .await?;
    script.wait_held().await;
    let other = refused(&s, &chat, &epics[0]).await?;
    script.release();
    wait_done(&s, &chat, 3).await?;
    assert_eq!(s.gw.turns(&other).await?, [] as [serde_json::Value; 0]);
    s.finish().await?;
    server.abort();
    Ok(())
}
