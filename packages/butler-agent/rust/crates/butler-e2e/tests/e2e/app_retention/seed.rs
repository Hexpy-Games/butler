//! Small retained App history for retention assertions.
#![allow(dead_code, reason = "shared by several E2E test binaries")]

use butler_e2e::e2e::scenario::Scenario;
use butler_platform::sqlite;
use rusqlite::Connection;
use std::time::{Duration, Instant};

const CHATS: u32 = 8;
const TURNS: u32 = 40;
/// The newest turns, still holding their progress events.
pub(crate) const UNCOMPACTED: u32 = 4;
const PROGRESS_EVENTS: u32 = 3;
const TURN_EVENTS: u32 = 8;
pub(crate) const SEEDED_AT: &str = "2000-01-01 00:00:00";

/// Seeds the history shape: `TURNS` terminal turns over `CHATS` chats whose
/// projections exist, except the first `UNCOMPACTED`, which still hold their
/// progress events and need compaction.
pub(crate) fn seed_history(db: &Connection, blob_bytes: usize) {
    seed_scale(db, CHATS, TURNS, blob_bytes);
}

/// A larger history uses the same retained-event and projection shape.
pub(crate) fn seed_scale(db: &Connection, chats: u32, turns: u32, blob_bytes: usize) {
    db.execute_batch(&format!(
        "PRAGMA synchronous=OFF; BEGIN;
         WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM n WHERE i<{chats}-1)
         INSERT INTO chats(id,title,kind,pinned,archived,created_at,updated_at)
           SELECT 'perf-c'||i,'Chat '||i,'chat',0,0,'2026-01-01T00:00:00.000Z','2026-01-01T00:00:00.000Z' FROM n;
         WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM n WHERE i<{turns}-1)
         INSERT INTO turns(id,chat_id,state,safe_status_label,created_at,updated_at)
           SELECT 'perf-t'||i,'perf-c'||(i%{chats}),'delivered','Delivered',
                  '2026-01-01T00:00:00.000Z','2026-01-01T00:00:00.000Z' FROM n;"
    ))
    .unwrap();
    seed_events(db, chats, turns, blob_bytes);
    db.execute_batch(&format!(
        "INSERT INTO app_terminal_turn_projections(turn_id,chat_id,terminal_state,
           progress_rows_json,delivery_metadata_json,source_event_high_water,compacted_at)
           SELECT t.id,t.chat_id,'delivered','[]',NULL,
                  (SELECT MAX(id) FROM events e WHERE e.turn_id=t.id AND e.turn_id<>''),'{SEEDED_AT}'
           FROM turns t WHERE {compacted};
         WITH RECURSIVE k(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM k WHERE i<4)
         INSERT INTO app_terminal_turn_progress_rows(turn_id,source_event_id,row_json)
           SELECT t.id,10000000+t.rowid*10+k.i,'{{\"id\":\"row\",\"kind\":\"used_tool\"}}'
           FROM turns t, k WHERE {compacted};
         COMMIT;",
        compacted = compacted_turns(),
    ))
    .unwrap();
}

/// The events: progress rows of the uncompacted turns first (the oldest, so
/// outside the replay tail), then every turn's ordinary turn events.
fn seed_events(db: &Connection, chats: u32, turns: u32, blob_bytes: usize) {
    let text = format!("hex(zeroblob({blob_bytes}))");
    db.execute_batch(&format!(
        "WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM n WHERE i<{last})
         INSERT INTO events(type,turn_id,payload_json,created_at)
           SELECT 'progress.summary','perf-t'||(i/{PROGRESS_EVENTS}),
             json_object('session_id','perf-c'||((i/{PROGRESS_EVENTS})%{chats}),
               'turn_id','perf-t'||(i/{PROGRESS_EVENTS}),
               'row',json_object('id','row-'||i,'kind','used_tool','state','running',
                 'safe_label',{text})),
             '2026-01-01T00:00:00.000Z' FROM n;
         WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM n WHERE i<{turn_last})
         INSERT INTO events(type,turn_id,payload_json,created_at)
           SELECT 'agent.turn_event','perf-t'||(i/{TURN_EVENTS}),
             json_object('session_id','perf-c'||((i/{TURN_EVENTS})%{chats}),
               'turn_id','perf-t'||(i/{TURN_EVENTS}),
               'event',json_object('kind',
                 CASE WHEN i%{TURN_EVENTS}={TURN_EVENTS}-1 THEN 'turn.completed'
                      ELSE 'tool.progress' END,
                 'payload',json_object('text',{text}))),
             '2026-01-01T00:00:00.000Z' FROM n;",
        last = UNCOMPACTED * PROGRESS_EVENTS - 1,
        turn_last = turns * TURN_EVENTS - 1,
    ))
    .unwrap();
}

/// SQL over `turns t`: the seeded turns whose projections already exist.
fn compacted_turns() -> String {
    format!("t.id LIKE 'perf-t%' AND CAST(substr(t.id,7) AS INTEGER)>={UNCOMPACTED}")
}

pub(crate) fn database(s: &Scenario) -> butler_platform::sqlite::Connection {
    sqlite::open(s.sandbox.data.join("app-server/butler-client.sqlite")).unwrap()
}

pub(crate) fn count(db: &Connection, sql: &str) -> i64 {
    db.query_row(sql, [], |row| row.get(0)).unwrap()
}

/// Waits (bounded) until no seeded turn holds retention work.
pub(crate) async fn wait_retention_settled(s: &Scenario) -> Duration {
    let started = Instant::now();
    tokio::time::timeout(Duration::from_secs(120), async {
        loop {
            let db = database(s);
            let pending = count(
                &db,
                "SELECT (SELECT COUNT(*) FROM events WHERE type='progress.summary')
                      + (SELECT COUNT(*) FROM turns t WHERE t.id LIKE 'perf-t%' AND NOT EXISTS
                           (SELECT 1 FROM app_terminal_turn_projections p WHERE p.turn_id=t.id))",
            );
            if pending == 0 {
                butler_e2e::assert_wall_clock_budget!(
                    started.elapsed(),
                    Duration::from_secs(120),
                    "retention left"
                );
                return started.elapsed();
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("retention did not settle")
}
