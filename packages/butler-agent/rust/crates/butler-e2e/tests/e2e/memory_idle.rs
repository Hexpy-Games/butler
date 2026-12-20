//! MEM-IDLE: a settled history memory graph does not write while idle.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]

use super::memory_fixture;
use crate::idle_resources::writes::quiet_after_settle;
use butler_platform::sqlite;
use memory_fixture::{idle_activity, initialize_empty, wait_parked};

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use butler_e2e::e2e::HarnessError;
use butler_e2e::e2e::scenario::{Fixture, Setup};
use butler_e2e::e2e::stop_intent::{instance_record, read_intent};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

const COMPLETED_WINDOWS: usize = 40;
const IDLE: Duration = Duration::from_secs(60);
const IDLE_READ_BUDGET: u64 = 128 * 1024;

/// Completed windows exercise the idle indexes without starting model work.
fn seed_graph(path: &Path) {
    let mut db = sqlite::open(path).unwrap();
    let tx = db.transaction().unwrap();
    {
        let mut job = tx.prepare_cached("INSERT INTO memory_projection_jobs(job_id,episode_id,revision,extraction_version,generation,extraction_model,reasoning_effort,observed_completion_job_ids,source_state,semantic_graph_state,episode_vectors_state,node_vectors_state,hot_cache_state,created_at) VALUES(?1,?1,'1','v3','synthetic','stub','low','[]','complete','complete','complete','complete','complete','2026-01-01T00:00:00Z')").unwrap();
        let mut window = tx.prepare_cached("INSERT INTO memory_projection_windows(window_ref,job_id,ordinal,source_refs_json,state) VALUES(?1,?2,0,'[]','complete')").unwrap();
        for index in 0..COMPLETED_WINDOWS {
            let id = format!("idle-{index:05}");
            job.execute([&id]).unwrap();
            window
                .execute(params![format!("window-{index:05}"), id])
                .unwrap();
        }
    }
    tx.execute("INSERT INTO memory_chunks(memory_chunk_id,source_key,current_revision,origin_kind,status,source_hash,created_at,updated_at) VALUES('deferred','explicit_record:deferred','1','user_input','complete','hash','2026-10-01T00:00:00Z','2026-10-01T00:00:00Z')", []).unwrap();
    tx.execute(r#"INSERT INTO memory_projection_jobs(job_id,episode_id,revision,extraction_version,generation,extraction_model,reasoning_effort,observed_completion_job_ids,source_state,semantic_graph_state,episode_vectors_state,node_vectors_state,hot_cache_state,created_at) VALUES('deferred','deferred','1','v3','synthetic','stub','low','[]','complete','{"state":"complete"}','{"state":"pending"}','{"state":"complete"}','{"state":"complete"}','2026-10-01T00:00:00Z')"#, []).unwrap();
    tx.execute("INSERT INTO memory_vector_units(unit_id,job_id,record_kind,owner_id,owner_revision,origin_kind,projection_text) VALUES('deferred','deferred','episode','deferred','1','user_input','A pending memory')", []).unwrap();
    tx.commit().unwrap();
}

fn data_version(db: &Connection) -> u64 {
    db.pragma_query_value(None, "data_version", |row| row.get(0))
        .unwrap()
}

fn readonly(path: &Path) -> butler_platform::sqlite::Connection {
    sqlite::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
}

fn signature(path: &Path) -> Option<(u64, SystemTime)> {
    std::fs::metadata(path)
        .ok()
        .map(|meta| (meta.len(), meta.modified().unwrap()))
}

fn seed_imported_message(data: &Path) {
    let path = data.join("runtime/conversation-store.sqlite");
    let canonical = sqlite::open(&path).unwrap();
    // Interleave unrelated writable WAL handles with the external writer. Their
    // close notifications must not consume the final committed source wakeup.
    let reader = sqlite::open(&path).unwrap();
    canonical.execute_batch("BEGIN IMMEDIATE").unwrap();
    let now = "2026-09-29T00:00:00.000Z";
    canonical.execute("INSERT INTO conversation_sessions(id,gateway_origin,created_at,updated_at,status,schema_version) VALUES('idle-recovery-session','app',?1,?1,'active',4)", [now]).unwrap();
    canonical.execute("INSERT INTO conversation_messages(id,session_id,seq,role,status,visibility,provenance,created_at,origin_kind) VALUES('idle-recovery-message','idle-recovery-session',1,'user','complete','user','imported',?1,'user_input')", [now]).unwrap();
    canonical.execute("INSERT INTO conversation_parts(id,message_id,part_index,kind,content_json,status) VALUES('idle-recovery-part','idle-recovery-message',0,'text','{\"text\":\"Remember this recovery fact\"}','complete')", []).unwrap();
    drop(reader);
    canonical
        .execute(
            "UPDATE conversation_public_source_state SET revision=revision+1 WHERE singleton=1",
            [],
        )
        .unwrap();
    canonical.execute_batch("COMMIT").unwrap();
}

fn hide_registered_message(graph: &Path) {
    let graph = sqlite::open(graph).unwrap();
    let cursor: String = graph
        .query_row(
            "SELECT value FROM memory_state WHERE key='canonical_catchup_message_cursor'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(cursor, "idle-recovery-message");
    graph.execute("UPDATE memory_projection_windows SET state='complete' WHERE job_id IN (SELECT j.job_id FROM memory_projection_jobs j, json_each(j.observed_completion_job_ids) observed WHERE observed.value LIKE 'catchup:message:idle-recovery-message:%')", []).unwrap();
    graph.execute("UPDATE memory_projection_jobs SET observed_completion_job_ids='[]' WHERE job_id IN (SELECT j.job_id FROM memory_projection_jobs j, json_each(j.observed_completion_job_ids) observed WHERE observed.value LIKE 'catchup:message:idle-recovery-message:%')", []).unwrap();
}

fn recovery_observations(graph: &Path) -> i64 {
    readonly(graph).query_row(
        "SELECT COUNT(*) FROM memory_projection_jobs j, json_each(j.observed_completion_job_ids) observed WHERE observed.value LIKE 'catchup:message:idle-recovery-message:%'",
        [], |row| row.get(0),
    ).unwrap()
}

fn catchup_message_cursor(graph: &Path) -> Option<String> {
    readonly(graph)
        .query_row(
            "SELECT value FROM memory_state WHERE key='canonical_catchup_message_cursor'",
            [],
            |row| row.get(0),
        )
        .optional()
        .unwrap()
}

pub(super) fn catchup_checkpoint_current(data: &Path, graph: &Path) -> bool {
    let source = readonly(&data.join("runtime/conversation-store.sqlite"));
    let (revision, identity): (String, String) = source
        .query_row(
            "SELECT CAST(s.revision AS TEXT),i.identity FROM conversation_public_source_state s,
             conversation_source_identity i WHERE s.singleton=1 AND i.singleton=1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    readonly(graph).query_row(
        "SELECT EXISTS(SELECT 1 FROM memory_state WHERE key='canonical_catchup_sweep_revision' AND value=?1)
         AND EXISTS(SELECT 1 FROM memory_state WHERE key='canonical_catchup_source_identity' AND value=?2)
         AND EXISTS(SELECT 1 FROM memory_state WHERE key='canonical_catchup_sweep_done' AND value='1')",
        params![revision, identity], |row| row.get(0),
    ).unwrap()
}

async fn wait_for_catchup_message_cursor(graph: &Path, expected: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    while catchup_message_cursor(graph).as_deref() != Some(expected) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "catch-up message cursor did not reach {expected}"
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

#[tokio::test]
async fn mem_idle_daily_cycle_and_crash_recovery() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = Setup::new("MEM-IDLE-RECOVERY")?
        .fixture(Fixture::Empty)
        .env("BUTLER_MEMORY_SYNC_TRACE", "1");
    let graph = initialize_empty(&setup.sandbox.data)?;
    let mut s = setup.start().await?;
    // The daily window starts once the startup sweep has parked the consumer.
    wait_parked(&s).await;
    let graph_db = readonly(&graph);
    let before = data_version(&graph_db);
    tokio::time::sleep(Duration::from_secs(3)).await;
    let daily_writes = data_version(&graph_db) - before;
    assert_eq!(daily_writes, 0, "idle daily graph writes");

    seed_imported_message(&s.sandbox.data);
    s.restart().await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    while recovery_observations(&graph) == 0 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert_eq!(
        recovery_observations(&graph),
        1,
        "initial registration missing"
    );
    // Registration observations commit before the catch-up cursor is saved.
    wait_for_catchup_message_cursor(&graph, "idle-recovery-message").await;
    hide_registered_message(&graph);
    assert_eq!(
        recovery_observations(&graph),
        0,
        "observation was not removed"
    );
    s.agent.kill9()?;
    assert!(
        instance_record(&s.sandbox.data).is_some(),
        "crash marker missing"
    );
    assert!(
        read_intent(&s.sandbox.data).is_none(),
        "crash had stop intent"
    );
    s.gw = s.agent.start_again().await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    while recovery_observations(&graph) == 0 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    print_sync_trace(&s.sandbox.logs);
    assert_eq!(
        recovery_observations(&graph),
        1,
        "unclean startup missed the source"
    );
    // Recovery has settled once the consumer parks with nothing left to do.
    wait_parked(&s).await;
    memory_fixture::settle(&s.sandbox.data).await?;
    let (_, settled) = quiet_after_settle(
        &s.sandbox.data,
        Some(&s.gw),
        &[],
        async || Ok(data_version(&graph_db)),
        Duration::from_secs(2),
    )
    .await?;
    let further_writes = data_version(&graph_db) - settled;
    eprintln!(
        "MEM-IDLE-RECOVERY daily_writes={daily_writes} recovery_observations=1 further_writes={further_writes}"
    );
    assert_eq!(further_writes, 0, "graph wrote after recovery settled");
    s.finish().await
}

#[tokio::test]
async fn mem_idle_has_no_graph_or_lock_writes() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = Setup::new("MEM-IDLE")?
        .fixture(Fixture::Empty)
        .env("BUTLER_MEMORY_SYNC_TRACE", "1");
    let graph = initialize_empty(&setup.sandbox.data)?;
    // Upgrade a legacy schema with an aged deferred backlog already present.
    seed_graph(&graph);
    let s = setup.start().await?;

    // The service discovered the generation and finished its first sweep.
    wait_parked(&s).await;
    // Wait for the first scheduler evaluation to arm this fresh data root.
    tokio::time::timeout(Duration::from_secs(90), async {
        loop {
            let view = s.gw.get("/memory/consolidation").await?;
            let marker = s
                .sandbox
                .data
                .join("state/scheduler/consolidation-cycle.json");
            if marker.exists() {
                assert!(view.data()["active"].is_null());
                assert!(view.data()["last_run"].is_null());
                return Ok::<_, HarnessError>(());
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("startup consolidation armed")?;

    let lock = s
        .sandbox
        .data
        .join("cognition/consolidation/locks/consolidation.lock");
    let coordinator = PathBuf::from(format!("{}.coord.sqlite", lock.display()));
    let graph_db = readonly(&graph);
    let lock_db = readonly(&coordinator);
    let initialized: bool = graph_db.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='idx_jobs_hot_cache') AND EXISTS(SELECT 1 FROM memory_state WHERE key='episode_fts_script_seeded') AND NOT EXISTS(SELECT 1 FROM memory_state WHERE key='episode_fts_script_cursor')",
        [], |row| row.get(0),
    ).unwrap();
    assert!(
        initialized,
        "background cache/FTS schema upgrade did not settle"
    );
    let sample = || -> Result<_, HarnessError> {
        let before_graph_version = data_version(&graph_db);
        let before_lock_version = data_version(&lock_db);
        let schedule = s
            .sandbox
            .data
            .join("state/scheduler/consolidation-cycle.json");
        let before_schedule = signature(&schedule);
        let before_graph = signature(&graph);
        let before_wal = signature(&PathBuf::from(format!("{}-wal", graph.display())));
        let before_lock = signature(&lock);
        // An unrelated filesystem miss must not turn an empty child list into an OS error.
        let absent = s.sandbox.root.join("absent-for-child-count");
        assert_eq!(
            std::fs::metadata(absent).unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
        let memory_workers_before = butler_platform::process_names::child_count(
            s.agent.pid().unwrap(),
            butler_platform::process_names::Role::Memory,
        )?;
        assert_eq!(memory_workers_before, 0);
        if let Some(workers) =
            butler_platform::process_control::usage::embedding_children(s.agent.pid().unwrap())?
        {
            assert!(
                workers.is_empty(),
                "deferred backlog loaded an embedding worker"
            );
        }
        Ok((
            before_graph_version,
            before_lock_version,
            schedule,
            before_schedule,
            before_graph,
            before_wal,
            before_lock,
        ))
    };
    let pid = s.agent.pid().unwrap();
    let perf = std::env::var("BUTLER_E2E_PERF").as_deref() == Ok("1");
    let (baseline, idle_started, usage_samples) = if perf {
        let baseline = sample()?;
        let idle_started = Instant::now();
        let usage_samples = idle_activity::sample_window(pid, IDLE, 12).await?;
        (baseline, idle_started, usage_samples)
    } else {
        memory_fixture::settle(&s.sandbox.data).await?;
        let (_, (baseline, idle_started, samples)) = quiet_after_settle(
            &s.sandbox.data,
            Some(&s.gw),
            &[],
            async || {
                let baseline = sample()?;
                let idle_started = Instant::now();
                let samples = tokio::spawn(idle_activity::sample_window(
                    pid,
                    Duration::from_secs(2),
                    12,
                ));
                Ok((baseline, idle_started, samples))
            },
            Duration::from_secs(2),
        )
        .await?;
        let usage_samples = samples
            .await
            .map_err(|error| HarnessError(error.to_string()))??;
        (baseline, idle_started, usage_samples)
    };
    let (
        before_graph_version,
        before_lock_version,
        schedule,
        before_schedule,
        before_graph,
        before_wal,
        before_lock,
    ) = baseline;
    let idle_window = idle_started.elapsed();
    let graph_commits = data_version(&graph_db) - before_graph_version;
    let leases = data_version(&lock_db) - before_lock_version;
    let graph_changed = signature(&graph) != before_graph;
    let wal_changed = signature(&PathBuf::from(format!("{}-wal", graph.display()))) != before_wal;
    let lock_changed = signature(&lock) != before_lock;
    let memory_workers = butler_platform::process_names::child_count(
        s.agent.pid().unwrap(),
        butler_platform::process_names::Role::Memory,
    )?;
    assert_eq!(memory_workers, 0);
    eprintln!(
        "MEM-IDLE memory_workers={memory_workers} idle_window={idle_window:?} graph_commits={graph_commits} graph_changed={graph_changed} wal_changed={wal_changed} lock_changed={lock_changed} leases={leases}"
    );
    assert_eq!(
        signature(&schedule),
        before_schedule,
        "idle scheduler write"
    );
    assert_eq!(graph_commits, 0, "graph transactions during idle");
    assert!(
        !graph_changed && !wal_changed,
        "graph files changed during idle"
    );
    assert!(!lock_changed, "consolidation lock changed during idle");
    assert_eq!(leases, 0, "consolidation leases during idle");
    assert_eq!(leases, 0, "idle leases with deferred backlog");
    if let Some(workers) =
        butler_platform::process_control::usage::embedding_children(s.agent.pid().unwrap())?
    {
        assert_eq!(workers, [] as [u32; 0]);
    }
    let pending: u64 = graph_db
        .query_row(
            "SELECT COUNT(*) FROM memory_vector_units WHERE state='pending'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(pending, 1);
    let completed: u64 = graph_db
        .query_row(
            "SELECT COUNT(*) FROM memory_projection_windows WHERE state='complete'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(completed, COMPLETED_WINDOWS as u64);
    if let Some(samples) = usage_samples {
        let (before, after) = (samples[0], samples[12]);
        let logical_reads = after
            .read_chars
            .zip(before.read_chars)
            .map(|(a, b)| a.saturating_sub(b));
        let physical_reads = after.read_bytes.saturating_sub(before.read_bytes);
        let logical_writes = after
            .write_chars
            .zip(before.write_chars)
            .map(|(a, b)| a.saturating_sub(b));
        let physical_writes = after.write_bytes.saturating_sub(before.write_bytes);
        eprintln!(
            "MEM-IDLE deferred_pending={pending} workers=0 rchar_delta={logical_reads:?} read_bytes_delta={physical_reads} wchar_delta={logical_writes:?} write_bytes_delta={physical_writes}"
        );
        assert!(
            logical_reads.is_none_or(|reads| reads < IDLE_READ_BUDGET),
            "idle logical reads: {logical_reads:?}"
        );
        idle_activity::assert_no_recurring_activity(
            "idle physical reads",
            &idle_activity::deltas(&samples, |sample| sample.read_bytes),
        );
        // wchar includes Tokio eventfd wakeups, not just filesystem writes.
        // Disk counters and the graph/WAL/lock signatures must stay unchanged.
        assert_eq!(physical_writes, 0, "idle physical writes");
    }
    s.finish().await
}

#[tokio::test]
async fn mem_idle_catches_changed_source_without_restart() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = Setup::new("MEM-IDLE-CHANGE")?
        .fixture(Fixture::Empty)
        .env("BUTLER_MEMORY_SYNC_TRACE", "1");
    let graph = initialize_empty(&setup.sandbox.data)?;
    let s = setup.start().await?;
    // Change the source only after the initial empty-source poll has parked.
    // Memory maintenance is service-owned; the CLI no longer exposes it.
    wait_parked(&s).await;
    assert_eq!(recovery_observations(&graph), 0);
    seed_imported_message(&s.sandbox.data);
    // The source revision changes without restarting or notifying the consumer.
    let changed_at = tokio::time::Instant::now();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(75);
    while catchup_message_cursor(&graph).as_deref() != Some("idle-recovery-message") {
        if tokio::time::Instant::now() >= deadline {
            print_sync_trace(&s.sandbox.logs);
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "changed source was not caught up"
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert_eq!(recovery_observations(&graph), 1);
    // A public inventory revision can change without adding another notice.
    // Complete reconciliation must checkpoint that revision durably too.
    let canonical = sqlite::open(s.sandbox.data.join("runtime/conversation-store.sqlite"))?;
    canonical.execute(
        "UPDATE conversation_public_source_state SET revision=revision+1 WHERE singleton=1",
        [],
    )?;
    drop(canonical);
    while !catchup_checkpoint_current(&s.sandbox.data, &graph) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "catch-up checkpoint did not reach a revision without new notices"
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    print_sync_trace(&s.sandbox.logs);
    eprintln!(
        "MEM-IDLE-CHANGE catchup_ms={}",
        changed_at.elapsed().as_millis()
    );
    s.finish().await
}

fn print_sync_trace(logs: &Path) {
    for number in 1..=3 {
        if let Ok(log) = std::fs::read_to_string(logs.join(format!("agent-{number}.log"))) {
            for line in log.lines().filter(|line| line.contains("-trace]")) {
                eprintln!("agent-{number}: {line}");
            }
        }
    }
}
