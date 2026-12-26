//! No model request that starts after a permanent deletion has answered holds
//! the deleted chat's text, and background work goes on once the purge is done.
mod answers;

use super::script::{remembering, run, say};
use super::support::*;
use super::{chat, delete, given_up, left_for_later};
use crate::memory_stubs::{graph_path, text_complete};
use crate::purged::purged;
use butler_e2e::e2e::{
    HarnessError,
    provider::{Provider, ReplyGate},
    scenario::Scenario,
};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

/// Interactive, memory and smart-group requests.
fn lists(provider: &Provider) -> [Vec<Value>; 3] {
    [
        provider.requests(),
        provider.memory_requests(),
        provider.smart_group_requests(),
    ]
}

fn marks(s: &Scenario) -> Result<[usize; 3], HarnessError> {
    Ok(lists(s.provider()?).map(|list| list.len()))
}

/// The requests after `from` that hold `needle`.
fn quoting(s: &Scenario, from: [usize; 3], needle: &str) -> Result<Vec<Value>, HarnessError> {
    Ok(lists(s.provider()?)
        .into_iter()
        .zip(from)
        .flat_map(|(list, from)| list.into_iter().skip(from))
        .filter(|request| request.to_string().contains(needle))
        .collect())
}

async fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(90);
    while !ready() {
        assert!(Instant::now() < deadline, "no {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn scripted(name: &str) -> Result<Scenario, HarnessError> {
    let s = remembering(name).await?;
    s.provider()?.set_chat_responder(answers::background);
    Ok(s)
}

/// Makes every deletion from the conversation store fail.
fn refuse_purge(s: &Scenario) -> Result<(), HarnessError> {
    open(s, CONVERSATIONS)?.execute_batch(
        "CREATE TRIGGER refuse_purge BEFORE DELETE ON conversation_messages \
         BEGIN SELECT RAISE(ABORT,'injected'); END;",
    )?;
    Ok(())
}

fn allow_purge(s: &Scenario) -> Result<(), HarnessError> {
    open(s, CONVERSATIONS)?.execute_batch("DROP TRIGGER refuse_purge")?;
    Ok(())
}

/// Sets the state of the oldest turn and returns the one it had. While that is
/// `admitted`, the turn counts as live and, its stop being refused too, the
/// purge removes nothing at all.
fn turn_state(s: &Scenario, state: &str) -> Result<String, HarnessError> {
    let db = open(s, BTCC)?;
    let oldest = "rowid=(SELECT min(rowid) FROM btcc_turns)";
    let sql = format!("SELECT semantic_state FROM btcc_turns WHERE {oldest}");
    let had = db.query_row(&sql, [], |row| row.get(0))?;
    let sql = format!("UPDATE btcc_turns SET semantic_state=?1 WHERE {oldest}");
    db.execute(&sql, [state])?;
    db.execute_batch(if state == "admitted" {
        "CREATE TRIGGER refuse_stop BEFORE UPDATE OF semantic_state ON btcc_turns \
         WHEN NEW.semantic_state='cancelled' BEGIN SELECT RAISE(ABORT,'injected'); END"
    } else {
        "DROP TRIGGER refuse_stop"
    })?;
    Ok(had)
}

/// Every projection job of at least `turns` turns has its text extracted.
fn extracted(s: &Scenario, turns: i64) -> bool {
    let complete = || -> Result<bool, HarnessError> {
        let graph = butler_platform::sqlite::open(graph_path(&s.sandbox.data)?)?;
        let sql = "SELECT count(*)>=?1 AND \
            min(json_extract(semantic_graph_state,'$.state')='complete') \
            FROM memory_projection_jobs";
        Ok(graph.query_row(sql, [turns], |row| row.get(0))?)
    };
    complete().unwrap_or(false)
}

#[tokio::test]
async fn extraction_waits_for_a_refused_purge() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = scripted("LATE-EXTRACTION").await?;
    s.agent.terminate().await?;
    refuse_purge(&s)?;
    s.gw = s.agent.start_again().await?;
    let (gone, kept) = (needle(), needle());
    let (a, b) = (chat(&s, "A").await?, chat(&s, "B").await?);
    say(&s, &a, &format!("The kettle serial is {gone}.")).await?;
    text_complete(&s.sandbox.data, 1).await?;
    let gate: ReplyGate = s.provider()?.hold_reply_matching(&gone, |request| {
        request["text"]["format"]["name"] == "memory_meaning_v4"
    });
    let before = marks(&s)?;
    say(&s, &a, &format!("The kettle {gone} is on the shelf.")).await?;
    let provider = s.provider()?;
    until("extraction of A", || {
        let requests = provider.memory_requests();
        requests[before[1]..]
            .iter()
            .any(|request| request.to_string().contains(&gone))
    })
    .await;

    let conversation: String = open(&s, CONVERSATIONS)?.query_row(
        "SELECT session_id FROM conversation_messages LIMIT 1",
        [],
        |row| row.get(0),
    )?;
    let finished = turn_state(&s, "admitted")?;

    delete(&s, &a).await?;
    let deleted = marks(&s)?;
    left_for_later(&s, 0).await?;
    // Nothing of A is removed yet, and no way of reading memory shows it.
    let recall = json!([
        ["recall_memory", {"cue":"kettle serial","include_vector":true}],
        ["read_conversation_session",
            {"conversation_session_id":conversation,"scope":"all_user_sessions"}],
    ]);
    run(&s, &b, "the kettle", recall, "Recalled.").await?;
    assert_eq!(quoting(&s, deleted, &gone)?, [] as [Value; 0]);
    turn_state(&s, &finished)?;
    say(&s, &b, &format!("The lamp colour is {kept}.")).await?;
    s.agent.terminate().await?;
    gate.release();
    let warned = given_up(&s)?;
    s.gw = s.agent.start_again().await?;
    left_for_later(&s, warned).await?;
    assert_eq!(quoting(&s, deleted, &gone)?, [] as [Value; 0]);
    // Extraction waits for the purge, also that of other chats: long enough
    // for one that does not wait to send its request.
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(s.provider()?.memory_requests().len(), deleted[1]);

    s.agent.terminate().await?;
    allow_purge(&s)?;
    s.gw = s.agent.start_again().await?;
    purged(&s, &a).await?;
    until("extraction of B", || extracted(&s, 2)).await;
    assert_eq!(quoting(&s, deleted, &gone)?, [] as [Value; 0]);
    assert_ne!(quoting(&s, deleted, &kept)?, [] as [Value; 0]);
    s.agent.terminate().await?;
    assert_eq!(holders(&s.sandbox.data, &gone)?, [] as [PathBuf; 0]);
    s.gw = s.agent.start_again().await?;
    s.finish().await
}

/// Two chats with two finished, extracted turns each, on an agent restarted a
/// day later: those turns are the finished day the nightly jobs read.
async fn a_day_later(s: &mut Scenario, gone: &str, kept: &str) -> Result<String, HarnessError> {
    let (a, b) = (chat(s, "A").await?, chat(s, "B").await?);
    for (chat, needle) in [(&a, gone), (&b, kept)] {
        say(s, chat, &format!("The kettle serial is {needle}.")).await?;
        say(s, chat, &format!("Remember that I keep {needle} at home.")).await?;
    }
    text_complete(&s.sandbox.data, 4).await?;
    s.agent.terminate().await?;
    let tomorrow = chrono::Utc::now().date_naive() + chrono::Days::new(1);
    let now = format!("{tomorrow}T00:00:30.000Z");
    crate::memory_fixture::arm_consolidation(&s.sandbox.data, &now)?;
    s.agent.launch.set_env("TZ", "UTC");
    s.agent.launch.set_env("BUTLER_E2E_APP_NOW", now);
    s.gw = s.agent.start_again().await?;
    let learning =
        s.gw.patch("/personalization", json!({"profiling":{"mode":"basic"}}))
            .await?;
    assert_eq!(learning.status, 200, "{}", learning.text);
    Ok(a)
}

/// Asks for a run once the memory writer is free: until then the answer is 409.
async fn consolidate(s: &Scenario) -> Result<String, HarnessError> {
    let id = uuid::Uuid::new_v4().to_string();
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        let reply =
            s.gw.post("/memory/consolidation", json!({"operation_id":id}))
                .await?;
        if reply.status != 409 || Instant::now() >= deadline {
            assert_eq!(reply.status, 202, "{}", reply.text);
            return Ok(id);
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

/// Waits for the end of run `id`, which has to be a complete one.
async fn consolidated(s: &Scenario, id: &str) -> Result<(), HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(90);
    loop {
        let events = s.gw.events_since(0).await?;
        if let Some(done) = events
            .iter()
            .find(|e| e["payload"]["operation_id"] == id && e["payload"]["sequence"] == 2)
        {
            assert_eq!(done["payload"]["phase"], "complete");
            return Ok(());
        }
        assert!(Instant::now() < deadline, "consolidation never ended");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

#[tokio::test]
async fn consolidation_waits_for_a_refused_purge() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = scripted("LATE-CONSOLIDATION").await?;
    let (gone, kept) = (needle(), needle());
    let a = a_day_later(&mut s, &gone, &kept).await?;
    // With a turn of A still live, nothing of A is removed.
    let finished = turn_state(&s, "admitted")?;

    delete(&s, &a).await?;
    let deleted = marks(&s)?;
    left_for_later(&s, 0).await?;
    let id = consolidate(&s).await?;
    // Long enough for a run that does not wait to send its first request.
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(marks(&s)?, deleted);
    // The next attempt, two seconds on, succeeds.
    turn_state(&s, &finished)?;
    consolidated(&s, &id).await?;
    purged(&s, &a).await?;
    assert_eq!(quoting(&s, deleted, &gone)?, [] as [Value; 0]);
    assert_ne!(quoting(&s, deleted, &kept)?, [] as [Value; 0]);
    s.agent.terminate().await?;
    assert_eq!(holders(&s.sandbox.data, &gone)?, [] as [PathBuf; 0]);
    s.gw = s.agent.start_again().await?;
    s.finish().await
}

#[tokio::test]
async fn a_deletion_cancels_a_held_consolidation_request() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = scripted("LATE-HELD").await?;
    let (gone, kept) = (needle(), needle());
    let a = a_day_later(&mut s, &gone, &kept).await?;
    let before = marks(&s)?;
    let gate = s.provider()?.hold_next_reply(&gone);
    let id = consolidate(&s).await?;
    let provider = s.provider()?;
    until("consolidation request quoting A", || {
        let requests = provider.requests();
        requests[before[0]..]
            .iter()
            .any(|request| request.to_string().contains(&gone))
    })
    .await;

    delete(&s, &a).await?;
    let deleted = marks(&s)?;
    // Both end while the reply is still held.
    purged(&s, &a).await?;
    consolidated(&s, &id).await?;
    gate.release();
    assert_eq!(quoting(&s, deleted, &gone)?, [] as [Value; 0]);
    s.agent.terminate().await?;
    assert_eq!(holders(&s.sandbox.data, &gone)?, [] as [PathBuf; 0]);
    s.gw = s.agent.start_again().await?;
    s.finish().await
}
