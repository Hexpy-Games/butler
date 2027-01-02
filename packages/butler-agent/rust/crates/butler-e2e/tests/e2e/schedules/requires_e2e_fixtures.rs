//! Deleted queued runs must neither wake the scheduler nor strand new work.
//! The stub tier wakes the scheduler through the fixture clock. The PERF tier
//! proves the scheduler's timer wake with real-time 60-second observation windows.
use super::*;
use crate::chats_initiated::support::{clock, create, report, runs};
use crate::idle_resources::writes::{Watch, quiet_after_settle};
use butler_platform::process_control::usage;

const HELD: &str = "2026-10-27T06:59:59.000Z";
const FREE: &str = "2026-10-27T07:00:00.000Z";
const LIVE: &str = "2026-10-27T07:00:30.000Z";

async fn setup(name: &str, now: &str) -> Result<(Scenario, String), HarnessError> {
    let mut cassette = butler_e2e::e2e::cassette::Cassette::load("TURN-01")?;
    cassette.exchanges.clear();
    let mut setup = Setup::new(name)?
        .stub_cassette(cassette)
        .env("TZ", "UTC")
        .env("BUTLER_E2E_APP_NOW", now)
        .env("BUTLER_MEMORY_SYNC_TRACE", "1");
    let address = setup.clock_control()?;
    crate::memory_fixture::initialize_empty(&setup.sandbox.data)?;
    let mut s = setup.start().await?;
    s.provider()?.set_chat_responder(|_| {
        Some(butler_e2e::e2e::provider::title_response(
            "Complete scheduled report.",
        ))
    });
    let reply = s.gw.patch("/settings", json!({"timezone":"UTC"})).await?;
    assert_eq!(reply.status, 200, "{reply:?}");
    // The idle window measures a settled Agent, not its one-time first-run memory work.
    crate::memory_fixture::finish_first_run(&mut s).await?;
    Ok((s, address))
}

async fn deleted(s: &Scenario) -> Result<(), HarnessError> {
    let reply = s.gw.get("/automations?include_deleted=true").await?;
    assert_eq!(reply.status, 200, "{reply:?}");
    let rows = reply.data()["automations"].as_array().unwrap().clone();
    let row = rows.iter().find(|row| row["id"] == "removed").unwrap();
    assert_eq!(row["state"], "deleted", "{row}");
    assert!(row["next_run_at"].is_null(), "{row}");
    Ok(())
}

async fn observe(s: &Scenario, address: &str) -> Result<(), HarnessError> {
    // Arm the file/commit observer while quiet hours still hold the deleted run.
    // Lifting via the fixture clock changes no files.
    let pid = s.agent.pid().unwrap();
    let perf = std::env::var("BUTLER_E2E_PERF").as_deref() == Ok("1");
    let (mut watch, before) = if perf {
        let watch = Watch::open_after_quiet_with_paths(&s.sandbox.data, &[&s.sandbox.logs]).await?;
        let before = usage::sample(pid)?.unwrap();
        clock(address, FREE).await?;
        tokio::time::sleep(Duration::from_secs(60)).await;
        (watch, before)
    } else {
        let sample = async || {
            let before = usage::sample(pid)?.unwrap();
            clock(address, FREE).await?;
            Ok::<_, HarnessError>(before)
        };
        quiet_after_settle(
            &s.sandbox.data,
            Some(&s.gw),
            &[&s.sandbox.logs],
            sample,
            Duration::from_secs(2),
        )
        .await?
    };
    let after = usage::sample(pid)?.unwrap();
    let cpu = after
        .cpu_time()
        .unwrap()
        .checked_sub(before.cpu_time().unwrap())
        .expect("CPU time must be monotonic");
    let writes = after.write_bytes - before.write_bytes;
    eprintln!(
        "DELETED-SCHEDULE idle_seconds={} disk_write_bytes={writes} cpu_ms={}",
        if perf { 60 } else { 2 },
        cpu.as_millis()
    );
    watch.assert_unchanged();
    assert_eq!(writes, 0, "physical writes during idle");
    drop(watch);
    assert!(
        cpu.as_secs_f64() <= 1.0,
        "scheduler spun after schedule deletion: {cpu:?}"
    );

    deleted(s).await?;
    assert_eq!(runs(s, "live").await?, [] as [Value; 0]);
    if perf {
        tokio::time::sleep(Duration::from_secs(30)).await;
        clock(address, LIVE).await?;
    } else {
        clock(address, "2026-10-27T07:00:31.000Z").await?;
        clock(address, "wake").await?;
    }
    let message = report(s, "live").await?;
    assert_eq!(message["text"], "Complete scheduled report.");
    if perf {
        tokio::time::sleep(Duration::from_secs(30)).await;
    }
    deleted(s).await?;
    let live = runs(s, "live").await?;
    assert_eq!(live.len(), 1, "{live:?}");
    assert_eq!(live[0]["state"], "succeeded", "{live:?}");
    assert_eq!(live[0]["scheduled_at"], LIVE, "{live:?}");
    assert_eq!(s.gw.turns("general").await?.len(), 1);
    Ok(())
}

#[tokio::test]
async fn deleted_queued_schedule_idle_cpu_and_writes() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, address) = setup("DELETED-SCHEDULE", HELD).await?;
    s.patch_settings(
        json!({"quiet_hours_start":"22:00", "quiet_hours_end":"07:00"}),
        "hold scheduled run",
    )
    .await?;
    create(&s, "removed", "general", HELD).await?;
    let dispatch = s.gw.post("/automations/dispatch-due", json!({})).await?;
    assert_eq!(dispatch.status, 202, "{dispatch:?}");
    let queued = runs(&s, "removed").await?;
    assert_eq!(queued.len(), 1, "{queued:?}");
    assert_eq!(queued[0]["state"], "queued", "{queued:?}");
    assert!(queued[0]["turn_id"].is_null());
    eprintln!(
        "DELETED-SCHEDULE before_delete_run={:?} messages={:?}",
        queued,
        s.gw.messages("general").await?
    );
    let reply = s.gw.delete("/automations/removed").await?;
    assert_eq!(reply.status, 200, "{reply:?}");
    create(&s, "live", "general", LIVE).await?;
    eprintln!(
        "DELETED-SCHEDULE after_delete_run={:?} messages={:?}",
        runs(&s, "removed").await?,
        s.gw.messages("general").await?
    );
    observe(&s, &address).await?;
    let records = runs(&s, "removed").await?;
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!(
        records[0]["state"], "skipped_target_unavailable",
        "{records:?}"
    );
    assert!(records[0]["turn_id"].is_null());
    s.finish().await
}

async fn seed_placeholder(s: &mut Scenario) -> Result<(), HarnessError> {
    s.agent.terminate().await?;
    let db = sqlite::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
    db.execute(
        "INSERT INTO messages(id,chat_id,role,text,status,created_at,updated_at) VALUES('legacy-placeholder','general','automation','Waiting for schedule','pending',?1,?1)",
        [HELD],
    )?;
    db.execute(
        "UPDATE app_automation_runs SET queued_message_id='legacy-placeholder' WHERE automation_id='removed'",
        [],
    )?;
    drop(db);
    s.gw = s.agent.start_again().await?;
    Ok(())
}

#[tokio::test]
async fn deleted_queued_schedule_removes_legacy_placeholder() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut s, _) = setup("DELETED-SCHEDULE-PLACEHOLDER", HELD).await?;
    s.patch_settings(
        json!({"quiet_hours_start":"22:00", "quiet_hours_end":"07:00"}),
        "hold scheduled run",
    )
    .await?;
    create(&s, "removed", "general", HELD).await?;
    let reply = s.gw.post("/automations/dispatch-due", json!({})).await?;
    assert_eq!(reply.status, 202, "{reply:?}");
    seed_placeholder(&mut s).await?;
    assert!(
        s.gw.messages("general")
            .await?
            .iter()
            .any(|m| m["id"] == "legacy-placeholder")
    );
    let reply = s.gw.delete("/automations/removed").await?;
    assert_eq!(reply.status, 200, "{reply:?}");
    let records = runs(&s, "removed").await?;
    let messages = s.gw.messages("general").await?;
    eprintln!("DELETED-SCHEDULE legacy_after_delete_run={records:?} messages={messages:?}");
    assert_eq!(records.len(), 1);
    assert_eq!(
        records[0]["state"], "skipped_target_unavailable",
        "{records:?}"
    );
    assert!(records[0]["completed_at"].is_string());
    assert!(records[0]["queued_message_id"].is_null());
    assert!(records[0]["turn_id"].is_null());
    assert!(!messages.iter().any(|m| m["id"] == "legacy-placeholder"));
    let events = s.gw.events_since(0).await?;
    assert_eq!(
        events
            .iter()
            .filter(|e| e["type"] == "message.deleted"
                && e["payload"]["message_id"] == "legacy-placeholder")
            .count(),
        1
    );
    // Deleting twice is harmless; the old message removal is published once.
    assert_eq!(s.gw.delete("/automations/removed").await?.status, 200);
    s.restart().await?;
    assert_eq!(runs(&s, "removed").await?, records);
    assert!(
        !s.gw
            .messages("general")
            .await?
            .iter()
            .any(|m| m["id"] == "legacy-placeholder")
    );
    s.finish().await
}

#[tokio::test]
async fn deleted_queued_schedule_existing_rows_idle_cpu_and_writes() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut s, address) = setup("DELETED-SCHEDULE-EXISTING", HELD).await?;
    s.patch_settings(
        json!({"quiet_hours_start":"22:00", "quiet_hours_end":"07:00"}),
        "hold scheduled run",
    )
    .await?;
    create(&s, "removed", "general", HELD).await?;
    let reply = s.gw.post("/automations/dispatch-due", json!({})).await?;
    assert_eq!(reply.status, 202, "{reply:?}");
    assert_eq!(runs(&s, "removed").await?[0]["state"], "queued");
    let reply = s.gw.delete("/automations/removed").await?;
    assert_eq!(reply.status, 200, "{reply:?}");
    // Recreate an older store's stranded queued state after the real deletion.
    // On the baseline this UPDATE leaves the already-queued row unchanged.
    s.agent.terminate().await?;
    let db = sqlite::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
    db.execute(
        "UPDATE app_automation_runs SET state='queued' WHERE automation_id='removed'",
        [],
    )?;
    drop(db);
    s.gw = s.agent.start_again().await?;
    create(&s, "live", "general", LIVE).await?;
    observe(&s, &address).await?;
    let records = runs(&s, "removed").await?;
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["state"], "queued");
    assert!(records[0]["turn_id"].is_null());
    s.finish().await
}
