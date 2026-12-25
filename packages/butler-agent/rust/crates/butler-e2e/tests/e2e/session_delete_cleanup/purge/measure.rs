//! Purging a large chat while another chat is read and used.
use super::script::{self, run, say};
use super::support::*;
use super::{chat, delete, purged};
use butler_e2e::e2e::{HarnessError, scenario::Scenario};
use serde_json::json;
use std::time::{Duration, Instant};

const OTHER_CHATS: usize = 40;

/// Numbers 0..`count` as the table `n(i)`.
fn numbers(count: usize) -> String {
    format!("WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM n WHERE i<{count}-1) ")
}

/// 3,000 turns, 6,000 messages and 60,000 events of `chat`.
fn seed_app(s: &Scenario, chat: &str, needle: &str) -> Result<(), HarnessError> {
    let (turns, messages, events) = (numbers(3_000), numbers(6_000), numbers(60_000));
    open(s, APP)?.execute_batch(&format!(
        "BEGIN;
         {turns} INSERT INTO turns(id,chat_id,state,safe_status_label,created_at,updated_at)
           SELECT 'big-t'||i,'{chat}','delivered','Delivered','2026-01-01T00:00:00.000Z','2026-01-01T00:00:00.000Z' FROM n;
         {messages} INSERT INTO messages(id,chat_id,role,text,status,created_at,updated_at,retryable)
           SELECT 'big-m'||i,'{chat}',CASE i%2 WHEN 0 THEN 'user' ELSE 'assistant' END,
             '{needle} message '||i,'delivered','2026-01-01T00:00:00.000Z','2026-01-01T00:00:00.000Z',0 FROM n;
         UPDATE messages SET text=text||' edited' WHERE chat_id='{chat}' AND id LIKE 'big-m%';
         {events} INSERT INTO events(type,turn_id,payload_json,created_at)
           SELECT 'agent.turn_event','big-t'||(i/20),
             json_object('session_id','{chat}','turn_id','big-t'||(i/20),
               'event',json_object('kind','tool.progress','payload',json_object('text','{needle}'))),
             '2026-01-01T00:00:00.000Z' FROM n;
         COMMIT;"
    ))?;
    Ok(())
}

/// The turns of `session` with 30,000 tool calls holding 4 KB results.
fn seed_turns(s: &Scenario, session: &str, needle: &str) -> Result<(), HarnessError> {
    let (turns, calls) = (numbers(3_000), numbers(30_000));
    let filler = "x".repeat(4_096);
    open(s, BTCC)?.execute_batch(&format!(
        "BEGIN;
         {turns} INSERT INTO btcc_records(record_id,kind,sha256,content_json)
           SELECT 'big-r'||i,'seeded','seeded','{{}}' FROM n;
         {turns} INSERT INTO btcc_turns(turn_id,session_id,inbox_id,trigger_key,original_message_id,
             original_message,admission_snapshot_ref,model_selection_json,context_json,semantic_state,revision,execution_fence)
           SELECT 'big-t'||i,'{session}','big-i'||i,'big-k'||i,'big-m'||(i*2),'{needle} turn '||i,
             'big-r'||i,'{{}}','{{}}','delivered',1,1 FROM n;
         {calls} INSERT INTO btcc_guided_tool_calls(call_id,turn_id,tool_name,raw_arguments,arguments_json,
             status,result_json,started_at,finished_at)
           SELECT 'big-c'||i,'big-t'||(i/10),'run_command','{{}}','{{}}','completed',
             json_object('stdout','{needle} {filler}'),'2026-01-01T00:00:00.000Z','2026-01-01T00:00:00.000Z' FROM n;
         COMMIT;"
    ))?;
    Ok(())
}

/// The same turns and messages in the conversation store.
fn seed_conversation(s: &Scenario, id: &str, needle: &str) -> Result<(), HarnessError> {
    let (turns, messages) = (numbers(3_000), numbers(6_000));
    open(s, CONVERSATIONS)?.execute_batch(&format!(
        "BEGIN;
         {turns} INSERT INTO conversation_turns(id,session_id,seq,actor,status,started_at,completed_at)
           SELECT 'big-t'||i,'{id}',1000+i,'user','complete','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z' FROM n;
         {messages} INSERT INTO conversation_messages(id,session_id,turn_id,seq,role,status,visibility,provenance,created_at)
           SELECT 'big-m'||i,'{id}','big-t'||(i/2),1000+i,CASE i%2 WHEN 0 THEN 'user' ELSE 'assistant' END,
             'complete','user','imported','2026-01-01T00:00:00Z' FROM n;
         {messages} INSERT INTO conversation_parts(id,message_id,part_index,kind,content_json,status)
           SELECT 'big-p'||i,'big-m'||i,0,'text',json_object('text','{needle} part '||i),'complete' FROM n;
         COMMIT;"
    ))?;
    Ok(())
}

/// 3,000 memory chunks of the conversation, each with a source, a node and its evidence.
fn seed_memory(s: &Scenario, conversation: &str, needle: &str) -> Result<(), HarnessError> {
    let chunks = numbers(3_000);
    super::graph(s)?.execute_batch(&format!(
        "BEGIN;
         {chunks} INSERT INTO memory_chunks(memory_chunk_id,source_key,current_revision,conversation_session_id,
             origin_kind,status,summary,summary_status,source_hash,created_at,updated_at)
           SELECT 'big-e'||i,'conversation_turn:big-t'||i,'v1','{conversation}','user_input','active',
             '{needle} summary '||i,'complete','h','2026-01-01','2026-01-01' FROM n;
         {chunks} INSERT INTO memory_chunk_sources(source_id,episode_id,revision,source_kind,conversation_session_id,
             conversation_message_id,part_id,scalar_pointer,byte_start,byte_end,content_hash,role,origin_kind,observed_at,basis)
           SELECT 'big-s'||i,'big-e'||i,'v1','conversation','{conversation}','big-m'||(i*2),'big-p'||(i*2),
             '/text',0,1,'h','user','user_input','2026-01-01','user_statement' FROM n;
         {chunks} INSERT INTO memory_nodes(id,type,label_original,identity_scope,created_at)
           SELECT 'big-n'||i,'entity','{needle} node '||i,'user','2026-01-01' FROM n;
         {chunks} INSERT INTO memory_evidence(node_id,source_id,episode_id,revision)
           SELECT 'big-n'||i,'big-s'||i,'big-e'||i,'v1' FROM n;
         COMMIT;"
    ))?;
    Ok(())
}

/// History of 40 other chats, and the keys it is stored under.
fn seed_others(s: &Scenario) -> Result<Vec<String>, HarnessError> {
    let (chats, rows) = (numbers(OTHER_CHATS), numbers(OTHER_CHATS * 50));
    open(s, APP)?.execute_batch(&format!(
        "BEGIN;
         {chats} INSERT INTO chats(id,title,kind,pinned,archived,created_at,updated_at)
           SELECT 'kept-c'||i,'Chat '||i,'chat',0,0,'2026-01-01T00:00:00.000Z','2026-01-01T00:00:00.000Z' FROM n;
         {rows} INSERT INTO turns(id,chat_id,state,safe_status_label,created_at,updated_at)
           SELECT 'kept-t'||i,'kept-c'||(i%{OTHER_CHATS}),'delivered','Delivered',
             '2026-01-01T00:00:00.000Z','2026-01-01T00:00:00.000Z' FROM n;
         {rows} INSERT INTO messages(id,chat_id,role,text,status,created_at,updated_at,retryable)
           SELECT 'kept-m'||i,'kept-c'||(i%{OTHER_CHATS}),'user','kept '||i||' '||hex(randomblob(512)),'delivered',
             '2026-01-01T00:00:00.000Z','2026-01-01T00:00:00.000Z',0 FROM n;
         COMMIT;"
    ))?;
    Ok((0..OTHER_CHATS).map(|i| format!("kept-c{i}")).collect())
}

/// Bytes the agent has written, where the system reports them per process.
fn written_bytes(s: &Scenario) -> Option<u64> {
    let io = std::fs::read_to_string(format!("/proc/{}/io", s.agent.pid()?)).ok()?;
    io.lines()
        .find_map(|line| line.strip_prefix("write_bytes: "))?
        .parse()
        .ok()
}

/// Reads `other`'s view until the receipt of `deleted` is gone; returns the
/// view latencies and how long the purge took.
async fn watch(
    s: &Scenario,
    deleted: &str,
    other: &str,
    started: Instant,
) -> Result<(Vec<Duration>, Duration), HarnessError> {
    let db = open(s, APP)?;
    let mut views = Vec::new();
    // Detects a hang only.
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let asked = Instant::now();
        let view =
            s.gw.get(&format!("/session-view?session_id={other}"))
                .await?;
        views.push(asked.elapsed());
        assert_eq!(view.status, 200, "{view:?}");
        let left = scalar(
            &db,
            "SELECT count(*) FROM app_session_delete_cleanups WHERE session_id=?1",
            deleted,
        )?;
        if left == 0 {
            return Ok((views, started.elapsed()));
        }
        assert!(Instant::now() < deadline, "not purged:\n{}", s.agent.logs());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn purge_of_a_large_chat_keeps_butler_responsive() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = script::setup("PURGE-LARGE")?;
    crate::memory_fixture::initialize_empty(&setup.sandbox.data)?;
    let mut s = script::start(setup).await?;
    // The big chat is not the first one purged.
    let earlier = chat(&s, "Earlier").await?;
    say(&s, &earlier, "Hello").await?;
    delete(&s, &earlier).await?;
    let text = needle();
    let big = chat(&s, "Big").await?;
    let other = chat(&s, "Other").await?;
    run(&s, &big, &text, json!([]), &format!("Reply {text}")).await?;
    say(&s, &other, "Hello").await?;
    crate::memory_fixture::settle(&s.sandbox.data).await?;
    purged(&s, &earlier).await?;
    s.agent.terminate().await?;
    let keys = chat_keys(&s, &big)?;
    let session = keys[1].clone();
    let conversation: String = open(&s, CONVERSATIONS)?.query_row(
        "SELECT conversation_session_id FROM conversation_bindings WHERE external_session_id=?1",
        [&session],
        |row| row.get(0),
    )?;
    seed_app(&s, &big, &text)?;
    seed_turns(&s, &session, &text)?;
    seed_conversation(&s, &conversation, &text)?;
    seed_memory(&s, &conversation, &text)?;
    let mut others = seed_others(&s)?;
    others.push(other.clone());
    s.gw = s.agent.start_again().await?;
    crate::memory_fixture::settle(&s.sandbox.data).await?;
    let pages: i64 =
        open(&s, APP)?.query_row("SELECT count(*) FROM messages_fts_data", [], |row| {
            row.get(0)
        })?;
    assert!(pages > 256, "a small search index: {pages} rows");
    let counts = |s: &Scenario| -> Result<_, HarnessError> {
        let app = open(s, APP)?;
        others
            .iter()
            .map(|chat| {
                Ok((
                    scalar(
                        &app,
                        "SELECT count(*) FROM messages WHERE chat_id=?1 AND id LIKE 'kept-%'",
                        chat,
                    )?,
                    scalar(
                        &app,
                        "SELECT count(*) FROM turns WHERE chat_id=?1 AND id LIKE 'kept-%'",
                        chat,
                    )?,
                ))
            })
            .collect::<Result<Vec<(i64, i64)>, HarnessError>>()
    };
    let before = counts(&s)?;
    let written = written_bytes(&s);

    let started = Instant::now();
    delete(&s, &big).await?;
    let delete_time = started.elapsed();
    let turn = async {
        let asked = Instant::now();
        say(&s, &other, "Still responsive?").await?;
        Ok::<_, HarnessError>(asked.elapsed())
    };
    let (watched, turn_time) = tokio::join!(watch(&s, &big, &other, started), turn);
    let ((mut views, purge_time), turn_time) = (watched?, turn_time?);
    let written = written
        .zip(written_bytes(&s))
        .map(|(before, after)| format!(" written_mb={}", (after - before) / 1_000_000))
        .unwrap_or_default();
    views.sort();
    let (p50, max) = (views[views.len() / 2], views[views.len() - 1]);
    eprintln!(
        "PURGE_MEASURE delete_ms={} purge_ms={}{written} view_p50_ms={} view_max_ms={} turn_ms={}",
        delete_time.as_millis(),
        purge_time.as_millis(),
        p50.as_millis(),
        max.as_millis(),
        turn_time.as_millis()
    );
    butler_e2e::assert_wall_clock_budget!(delete_time, Duration::from_secs(5), "delete reply");
    butler_e2e::assert_wall_clock_budget!(max, Duration::from_secs(3), "slowest view");
    assert_eq!(counts(&s)?, before);
    s.agent.terminate().await?;
    assert_eq!(
        holders(&s.sandbox.data, &text)?,
        [] as [std::path::PathBuf; 0]
    );
    s.gw = s.agent.start_again().await?;
    s.finish().await
}
