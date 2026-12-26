//! Rule changes wait for a short memory queue lock, and interrupted ones finish
//! once a long one clears.

use super::{forget, support};
use butler_e2e::e2e::{
    HarnessError,
    scenario::{Fixture, Setup},
};
use serde_json::json;
use std::{fs, io::ErrorKind, path::Path, time::Duration};

#[tokio::test]
async fn rules_crash_recovery_finishes_after_queue_lock_clears() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    tokio::try_join!(
        recover_after_lock("update_explicit_memory"),
        recover_after_lock("forget_explicit_memory")
    )?;
    Ok(())
}

/// Holds the memory queue lock, as another writer does.
fn lock_queue(queue: &Path) -> Result<rusqlite::Connection, HarnessError> {
    let lock = rusqlite::Connection::open(queue.join("sync.jsonl.coord.sqlite"))?;
    lock.busy_timeout(Duration::from_secs(5))?;
    lock.execute_batch("BEGIN EXCLUSIVE")?;
    Ok(lock)
}

#[tokio::test]
async fn rules_save_waits_for_a_short_queue_lock() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = Setup::new("RULES-SHORT-LOCK")?
        .fixture(Fixture::Empty)
        .stub_cassette(forget::stub()?);
    let s = forget::start(setup).await?;
    let memory = s.sandbox.data.join("cognition/memory");
    let queue = memory.join("queue");
    fs::create_dir_all(&queue)?;
    let lock = lock_queue(&queue)?;
    s.gw.say("general", forget::GLOBAL).await?;
    let pending = memory.join("rules/pending.json");
    support::until(|| pending.exists()).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    drop(lock);
    support::until(|| !pending.exists() && support::active_rules(&s.sandbox.data).len() == 1).await;
    let sync = queue.join("sync.jsonl");
    support::until(|| {
        fs::read_to_string(&sync).is_ok_and(|text| text.lines().all(|line| line.trim().is_empty()))
    })
    .await;
    let log = fs::read_to_string(s.sandbox.logs.join("agent-1.log"))?;
    assert!(!log.contains("memory_queue_"), "{log}");
    assert!(!queue.join("dead-letter.jsonl").exists());
    s.finish().await
}

async fn recover_after_lock(tool_name: &str) -> Result<(), HarnessError> {
    let setup = Setup::new(&format!("RULES-CRASH-LOCK-{tool_name}"))?
        .fixture(Fixture::Empty)
        .stub_cassette(forget::stub()?)
        .env("BUTLER_E2E_RULE_CRASH_POINTS", "1")
        .env("BUTLER_MEMORY_SYNC_TRACE", "1");
    let mut s = forget::start(setup).await?;
    let output = support::tool(&s, "general", forget::GLOBAL, "update_explicit_memory").await?;
    assert_eq!(output["ok"], true, "{output}");
    support::committed(&s.sandbox.data, &output).await;
    let originals = support::active_rules(&s.sandbox.data);
    assert_eq!(originals.len(), 1);
    let original = &originals[0];
    s.provider()?
        .add_placeholder("TARGET", original["handle"].as_str().unwrap());

    let state = s.sandbox.data.join("state");
    fs::write(
        state.join("rule-crash-arm.json"),
        json!({"stage":"receipt"}).to_string(),
    )?;
    let correction = tool_name == "update_explicit_memory";
    let user = if correction {
        forget::CORRECT
    } else {
        forget::FORGET
    };
    let reply = s.provider()?.hold_after_tool(user);
    s.gw.say("general", user).await?;
    let reached = state.join("rule-crash-reached.json");
    support::until(|| {
        support::read_json(&reached).is_some_and(|value| value["stage"] == "receipt")
    })
    .await;
    let boundary = support::read_json(&reached).unwrap();
    let operation_id = boundary["operation_id"].as_str().unwrap();

    s.agent.kill9()?;
    let memory = s.sandbox.data.join("cognition/memory");
    let queue = memory.join("queue");
    let lock = lock_queue(&queue)?;
    reply.release();
    s.restart().await?;

    let log = s.sandbox.logs.join("agent-2.log");
    support::until(|| fs::read_to_string(&log).is_ok_and(|log| log.contains("memory_queue_busy")))
        .await;
    let park_count = || -> Result<usize, HarnessError> {
        Ok(fs::read_to_string(&log)?
            .lines()
            .filter(|line| line.contains("[memory-sync-trace] park"))
            .count())
    };
    let before = park_count()?;
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(
        park_count()? - before <= 20,
        "the consumer ignored its backoff"
    );
    let rules = memory.join("rules");
    let pending = rules.join("pending.json");
    assert!(pending.exists());

    drop(lock);
    support::until(|| !pending.exists()).await;
    let record_id = original["record_id"].as_str().unwrap();
    let binding = support::read_json(&rules.join(format!("{record_id}.source.json"))).unwrap();
    let operations: Vec<_> = binding["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|operation| operation["operation_id"].as_str().unwrap())
        .collect();
    assert_eq!(
        operations,
        [output["operation_id"].as_str().unwrap(), operation_id]
    );
    assert_eq!(fs::read_dir(rules.join("operations"))?.count(), 2);
    assert_eq!(
        fs::read_dir(rules.join("archive").join(record_id))?.count(),
        1
    );

    let sync = queue.join("sync.jsonl");
    support::until(|| {
        fs::read_to_string(&sync).is_ok_and(|text| text.lines().all(|line| line.trim().is_empty()))
    })
    .await;
    let dead_letters = match fs::read_to_string(queue.join("dead-letter.jsonl")) {
        Ok(text) => text.lines().count(),
        Err(error) if error.kind() == ErrorKind::NotFound => 0,
        Err(error) => return Err(error.into()),
    };
    assert!(dead_letters <= 10, "{dead_letters} dead-letter lines");

    let section = support::active_section(&s, "general", forget::ASK).await?;
    assert!(!section.contains("5400"));
    if correction {
        assert!(section.contains("6401"));
        assert_eq!(support::active_rules(&s.sandbox.data).len(), 1);
    } else {
        assert!(!section.contains("6401"));
        assert_eq!(
            support::active_rules(&s.sandbox.data),
            [] as [serde_json::Value; 0]
        );
    }
    s.finish().await?;
    Ok(())
}
