//! A permanent deletion removes the chat's text everywhere, and nothing else.
mod learned;
mod measure;
mod own;
mod project;
mod queued;
mod running;
mod script;
pub(crate) mod support;
mod twin;
mod waiting;

use crate::idle_resources::writes::quiet_after_settle;
use crate::memory_stubs::{graph_path, text_complete};
use crate::purged::purged;
use crate::rule_support as rules;
use butler_e2e::e2e::{HarnessError, scenario::Scenario};
use butler_platform::sqlite;
use script::{instruct, remembering, run, say};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use support::*;
use twin::*;

async fn chat(s: &Scenario, title: &str) -> Result<String, HarnessError> {
    rules::new_chat(s, title).await
}

async fn delete(s: &Scenario, chat: &str) -> Result<(), HarnessError> {
    let reply =
        s.gw.delete(&format!("/sessions/{chat}?permanent=true"))
            .await?;
    assert_eq!(reply.status, 200, "{reply:?}");
    Ok(())
}

#[tokio::test]
async fn purge_removes_text_and_keeps_a_twin_chat() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = remembering("PURGE-TWIN").await?;
    let Twins { a, b, lasting } = twins(&s).await?;
    // A turn of B prepared while A's memory existed.
    say(&s, &b.0, "What do you know?").await?;
    text_complete(&s.sandbox.data, 10).await?;
    s.agent.terminate().await?;
    // A start blanks the model payloads of finished turns; compare after one.
    s.gw = s.agent.start_again().await?;
    s.agent.terminate().await?;
    let data = s.sandbox.data.clone();
    seed_leftovers(&s, &a.0, &a.1)?;
    seed_leftovers(&s, &b.0, &b.1)?;
    seed_tool_use(&s, &a.0, &a.1)?;
    assert_stored(&holders(&data, &a.1)?);
    let held = stores(&holders(&data, &b.1)?);
    let keys = chat_keys(&s, &b.0)?;
    let rows = lasting_rows(&s, &keys)?;
    s.gw = s.agent.start_again().await?;
    let totals = usage(&s).await?;
    let probe = &totals["tools"]["byTool"][TOOL];
    assert_eq!(
        (&probe["calls"], &probe["failures"]),
        (&json!(1), &json!(1))
    );
    let other_view = format!("/session-view?session_id={}", b.0);
    let history = s.gw.get(&other_view).await?;
    assert_eq!(history.status, 200, "{history:?}");

    delete(&s, &a.0).await?;
    purged(&s, &a.0).await?;
    let view =
        s.gw.get(&format!("/session-view?session_id={}", a.0))
            .await?;
    assert_eq!(view.status, 404, "{view:?}");
    assert!(!s.gw.get("/sessions").await?.text.contains(&a.0));
    let after = s.gw.get(&other_view).await?;
    assert_eq!(after.status, 200, "{after:?}");
    assert_eq!(
        lasting_view(after.data().clone()),
        lasting_view(history.data().clone())
    );
    let listed = instructions(&s).await?;
    for kept in &lasting {
        assert!(listed.contains(kept), "{kept} is not listed: {listed}");
    }
    assert_eq!(usage(&s).await?, totals);
    let visits = visited(&s).await?;
    assert!(visits.contains(&b.1) && !visits.contains(&a.1), "{visits}");
    s.agent.terminate().await?;
    // A purge leaves the chat's own workspace folder and the files made in it.
    let workspace = PathBuf::from("chats").join(&a.0);
    let mut left = holders(&data, &a.1)?;
    left.retain(|path| !path.starts_with(&workspace));
    assert_eq!(left, [] as [PathBuf; 0]);
    assert_eq!(stores(&holders(&data, &b.1)?), held);
    assert_eq!(lasting_rows(&s, &keys)?, rows);

    s.gw = s.agent.start_again().await?;
    let first = s.provider()?.requests().len();
    say(&s, &b.0, "And now?").await?;
    let requests = s.provider()?.requests();
    let request = requests[first..]
        .iter()
        .find(|request| request.to_string().contains("And now?"))
        .unwrap();
    assert!(request.to_string().contains(&b.1), "B lost its history");
    let applied = rules::instruction_section(request);
    for kept in &lasting {
        assert!(
            applied.contains(kept),
            "{kept} no longer applies: {applied}"
        );
    }
    // A forgotten rule of A must not stay at the head of the memory queue.
    let queue = data.join("cognition/memory/queue/sync.jsonl");
    let drained = || std::fs::read_to_string(&queue).is_ok_and(|text| text.trim().is_empty());
    rules::until(drained).await;
    let later = format!("Use {} style.", needle());
    instruct(&s, &b.0, &later, "always", None).await?;
    rules::until(drained).await;
    s.finish().await
}

fn graph(s: &Scenario) -> Result<sqlite::Connection, HarnessError> {
    Ok(sqlite::open(graph_path(&s.sandbox.data)?)?)
}

/// Conversations whose sources support `node` or any edge that touches it.
fn supporters(db: &rusqlite::Connection, node: &str) -> Result<Vec<String>, HarnessError> {
    strings(
        db,
        "SELECT DISTINCT s.conversation_session_id FROM memory_chunk_sources s WHERE s.source_id IN (
           SELECT source_id FROM memory_evidence WHERE node_id=?1
           UNION SELECT v.chunk_source_id FROM edge_evidence v JOIN edges e USING(edge_id)
             WHERE e.source_node_id=?1 OR e.target_node_id=?1)",
        node,
    )
}

fn conversation(keys: &[String], s: &Scenario) -> Result<String, HarnessError> {
    let db = open(s, CONVERSATIONS)?;
    let mut found = None;
    for key in keys {
        let sql = "SELECT count(*) FROM conversation_sessions WHERE id=?1";
        if scalar(&db, sql, key)? == 1 {
            found = Some(key.clone());
        }
    }
    Ok(found.expect("a conversation among the chat's keys"))
}

#[tokio::test]
async fn purge_keeps_a_memory_shared_by_two_chats() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = remembering("PURGE-SHARED").await?;
    let own = needle();
    let fact = format!("{} likes green tea.", script::SHARED);
    let a = chat(&s, "A").await?;
    let b = chat(&s, "B").await?;
    say(&s, &a, &fact).await?;
    say(&s, &a, &format!("The kettle serial is {own}.")).await?;
    text_complete(&s.sandbox.data, 2).await?;
    say(&s, &b, &fact).await?;
    embedded(&s, 3).await?;
    s.agent.terminate().await?;
    let data = s.sandbox.data.clone();
    let (a_conversation, b_conversation) = (
        conversation(&chat_keys(&s, &a)?, &s)?,
        conversation(&chat_keys(&s, &b)?, &s)?,
    );
    let label = "SELECT label_original FROM memory_nodes WHERE id=?1";
    let (shared, kept, kept_label) = {
        let db = graph(&s)?;
        let targets = strings(
            &db,
            "SELECT DISTINCT target_node_id FROM edges WHERE rel_type=?1",
            "identity_match",
        )?;
        assert_eq!(targets.len(), 1, "B's entity was not merged with A's");
        let supported = supporters(&db, &targets[0])?;
        assert!(supported.contains(&a_conversation), "{supported:?}");
        assert!(supported.contains(&b_conversation), "{supported:?}");
        db.execute(
            "INSERT INTO memory_nodes(id,type,label_original,identity_scope,created_at) \
             VALUES('unsupported','entity','Unsupported','user','2026-01-01')",
            [],
        )?;
        let sources = strings(
            &db,
            "SELECT DISTINCT source_node_id FROM edges WHERE target_node_id=?1 \
             AND rel_type='identity_match'",
            &targets[0],
        )?;
        assert_eq!(sources.len(), 1, "{sources:?}");
        let name: String = db.query_row(label, [&sources[0]], |row| row.get(0))?;
        (targets[0].clone(), sources[0].clone(), name)
    };
    assert_ne!(holders(&data, &own)?, [] as [PathBuf; 0]);
    s.gw = s.agent.start_again().await?;
    delete(&s, &a).await?;
    purged(&s, &a).await?;
    s.agent.terminate().await?;
    {
        let db = graph(&s)?;
        // A's node goes with its words; B's own node is the memory that stays.
        let nodes = "SELECT count(*) FROM memory_nodes WHERE id=?1";
        assert_eq!(scalar(&db, nodes, &shared)?, 0);
        assert_eq!(supporters(&db, &kept)?, [b_conversation.as_str()]);
        let name: String = db.query_row(label, [&kept], |row| row.get(0))?;
        assert_eq!(name, kept_label);
        assert_eq!(scalar(&db, nodes, "unsupported")?, 1);
        for (table, column) in [
            ("memory_nodes", "label_original"),
            ("memory_claims", "statement"),
            ("memory_source_text", "source_id"),
            ("memory_vector_units", "projection_text"),
        ] {
            let sql = format!("SELECT count(*) FROM {table} WHERE instr({column},?1)>0");
            assert_eq!(scalar(&db, &sql, &own)?, 0, "{table}");
        }
    }
    assert_eq!(holders(&data, &own)?, [] as [PathBuf; 0]);
    s.gw = s.agent.start_again().await?;
    let recall = json!([["recall_memory", {"cue":script::SHARED,"scope":"all_user_sessions"}]]);
    let turn = run(&s, &b, "recall", recall, "Recalled.").await?;
    let found = rules::result(&s, &b, &turn, "recall_memory").await?;
    assert!(found.to_string().contains("green tea"), "{found}");
    assert!(!found.to_string().contains(&own), "{found}");
    s.finish().await
}

/// Purge steps the agent gave up on, as its structured log counts them.
fn given_up(s: &Scenario) -> Result<usize, HarnessError> {
    let mut count = 0;
    for entry in std::fs::read_dir(s.sandbox.data.join("logs/agent/main"))? {
        let text = std::fs::read_to_string(entry?.path())?;
        count += text
            .matches("Purge of a deleted conversation is left for later")
            .count();
    }
    Ok(count)
}

/// Waits until this start of the agent reports a purge it could not finish.
async fn left_for_later(s: &Scenario, before: usize) -> Result<(), HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(60);
    while given_up(s)? <= before {
        assert!(
            Instant::now() < deadline,
            "no purge was attempted:\n{}",
            s.agent.logs()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    Ok(())
}

fn receipt(s: &Scenario, chat: &str) -> Result<(String, Option<String>), HarnessError> {
    Ok(open(s, APP)?.query_row(
        "SELECT session_hint,keys_json FROM app_session_delete_cleanups WHERE session_id=?1",
        [chat],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

#[tokio::test]
async fn purge_resumes_after_restart() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = script::setup("PURGE-RESUME")?;
    crate::memory_fixture::initialize_empty(&setup.sandbox.data)?;
    let mut s = script::start(setup).await?;
    let text = needle();
    let a = chat(&s, &format!("Title {text}")).await?;
    let other = chat(&s, "Other").await?;
    run(&s, &a, &text, json!([]), &format!("Reply {text}")).await?;
    crate::memory_fixture::settle(&s.sandbox.data).await?;
    s.agent.terminate().await?;
    let data = s.sandbox.data.clone();
    assert_ne!(holders(&data, &text)?, [] as [PathBuf; 0]);
    open(&s, BTCC)?.execute_batch(
        "CREATE TRIGGER refuse_purge BEFORE DELETE ON btcc_turns \
         BEGIN SELECT RAISE(ABORT,'injected'); END;",
    )?;
    s.gw = s.agent.start_again().await?;
    delete(&s, &a).await?;
    assert!(!s.gw.get("/sessions").await?.text.contains(&a));
    left_for_later(&s, 0).await?;
    assert!(receipt(&s, &a)?.1.is_some(), "the receipt kept no keys");
    say(&s, &other, "Still there?").await?;
    s.agent.terminate().await?;
    // The turn store's failure keeps no other store's text.
    let left = holders(&data, &text)?;
    assert!(
        !left
            .iter()
            .any(|path| path.starts_with("app-server") || path.starts_with("runtime/conversation")),
        "{left:#?}"
    );
    open(&s, BTCC)?.execute_batch("DROP TRIGGER refuse_purge")?;
    s.gw = s.agent.start_again().await?;
    purged(&s, &a).await?;
    crate::memory_fixture::settle(&s.sandbox.data).await?;
    let sample = async || {
        let db = open(&s, APP)?;
        let before: i64 = db.query_row("PRAGMA data_version", [], |r| r.get(0))?;
        Ok::<_, HarnessError>((db, before))
    };
    let idle = Duration::from_secs(2);
    let (mut watch, (db, before)) =
        quiet_after_settle(&s.sandbox.data, Some(&s.gw), &[], sample, idle).await?;
    let after: i64 = db.query_row("PRAGMA data_version", [], |r| r.get(0))?;
    assert_eq!(after, before, "idle App DB commits after the purge");
    watch.assert_unchanged();
    s.agent.terminate().await?;
    assert_eq!(holders(&data, &text)?, [] as [PathBuf; 0]);
    s.gw = s.agent.start_again().await?;
    s.finish().await
}

/// Approval `request`, pending for `session`.
fn seed_approval(s: &Scenario, session: &str, request: &str) -> Result<(), HarnessError> {
    open(s, BTCC)?.execute("INSERT INTO btcc_authority_requests(request_id,request_ref,identity_sha256,owner_session_id,source_session_id,source_turn_id,source_work_id,workspace_path,plan_revision_id,action_key,authority_generation,capability,normalized_target,normalized_input_json,model_ref,reasoning_effort,category,reason,executable,command_count,decision,allow_scope,schedule_client_message_id,schedule_input_text,outcome,created_at,updated_at)
      VALUES(?2,?2,?2,?1,?1,?2,?2,'',?2,?2,1,'run_command',?2,'{}','custom/stub','low','command',?2,'run_command',1,'pending','once',?2,'','pending','2026-01-01','2026-01-01')", [session, request])?;
    Ok(())
}

/// The turn, conversation and memory rows of the deleted chat.
fn left_behind(s: &Scenario, keys: &[String]) -> Result<String, HarnessError> {
    Ok(format!(
        "{:?} {:?} {:?}",
        keyed(&*open(s, BTCC)?, keys)?,
        keyed(&*open(s, CONVERSATIONS)?, keys)?,
        keyed(&*graph(s)?, keys)?,
    ))
}

/// Starts the agent, waits for its refused purge and checks nothing was removed.
async fn refused(s: &mut Scenario, keys: &[String], chat: &str) -> Result<(), HarnessError> {
    let before = left_behind(s, keys)?;
    let warned = given_up(s)?;
    s.gw = s.agent.start_again().await?;
    left_for_later(s, warned).await?;
    s.agent.terminate().await?;
    assert_eq!(left_behind(s, keys)?, before);
    receipt(s, chat)?;
    Ok(())
}

#[tokio::test]
async fn purge_with_an_owned_key_deletes_nothing() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = remembering("PURGE-OWNED").await?;
    let text = needle();
    let a = chat(&s, "A").await?;
    let living = chat(&s, "Living").await?;
    work(&s, &a, &text).await?;
    let rule = format!("Use {text} style.");
    instruct(&s, &a, &rule, "this chat", None).await?;
    text_complete(&s.sandbox.data, 2).await?;
    s.agent.terminate().await?;
    let keys: Vec<String> = chat_keys(&s, &a)?.into_iter().skip(1).collect();
    // The first attempt stops before it removes anything.
    open(&s, APP)?.execute_batch(
        "CREATE TRIGGER refuse_purge BEFORE UPDATE OF keys_json ON app_session_delete_cleanups \
         BEGIN SELECT RAISE(ABORT,'injected'); END;",
    )?;
    s.gw = s.agent.start_again().await?;
    delete(&s, &a).await?;
    left_for_later(&s, 0).await?;
    s.agent.terminate().await?;
    let hint = receipt(&s, &a)?.0;
    open(&s, APP)?.execute(
        "UPDATE chats SET runtime_session_hint=?1 WHERE id=?2",
        [&hint, &living],
    )?;
    seed_approval(&s, &hint, "living")?;
    open(&s, APP)?.execute_batch("DROP TRIGGER refuse_purge")?;
    refused(&mut s, &keys, &a).await?;
    let closed: Option<String> = open(&s, BTCC)?.query_row(
        "SELECT close_reason FROM btcc_authority_requests WHERE request_id='living'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(closed, None, "the living chat's approval was closed");
    let rules_folder = s.sandbox.data.join("cognition/memory/rules");
    assert!(
        !holders(&rules_folder, &text)?.is_empty(),
        "its rule is gone"
    );

    // The key is free again, but another session holds the same conversation.
    open(&s, APP)?.execute(
        "UPDATE chats SET runtime_session_hint=NULL WHERE id=?1",
        [&living],
    )?;
    let conversations = open(&s, CONVERSATIONS)?;
    conversations.execute(
        "CREATE TEMP TABLE shared AS SELECT * FROM conversation_bindings \
         WHERE external_session_id=?1",
        [&hint],
    )?;
    conversations.execute_batch(
        "UPDATE shared SET external_session_id='butler/app-another';
         INSERT INTO conversation_bindings SELECT * FROM shared;",
    )?;
    drop(conversations);
    refused(&mut s, &keys, &a).await?;
    s.gw = s.agent.start_again().await?;
    s.finish().await
}

#[tokio::test]
async fn archiving_a_chat_created_again_leaves_its_context() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = script::setup("PURGE-AGAIN")?;
    crate::memory_fixture::initialize_empty(&setup.sandbox.data)?;
    let mut s = script::start(setup).await?;
    let a = chat(&s, "A").await?;
    say(&s, &a, "First life.").await?;
    crate::memory_fixture::settle(&s.sandbox.data).await?;
    s.agent.terminate().await?;
    open(&s, BTCC)?.execute_batch(
        "CREATE TRIGGER refuse_purge BEFORE DELETE ON btcc_turns \
         BEGIN SELECT RAISE(ABORT,'injected'); END;",
    )?;
    s.gw = s.agent.start_again().await?;
    delete(&s, &a).await?;
    left_for_later(&s, 0).await?;
    let again =
        s.gw.post("/sessions", json!({"kind":"chat","session_hint":a}))
            .await?;
    assert_eq!(again.status, 201, "{again:?}");
    assert_eq!(again.data()["session"]["id"], a.as_str());
    say(&s, &a, "Second life.").await?;
    crate::memory_fixture::settle(&s.sandbox.data).await?;
    let conversation: String = open(&s, CONVERSATIONS)?.query_row(
        "SELECT conversation_session_id FROM conversation_bindings WHERE external_session_id=?1",
        [&receipt(&s, &a)?.0],
        |row| row.get(0),
    )?;
    let hash = format!("{:x}", Sha256::digest(conversation.as_bytes()));
    let sessions = s.sandbox.data.join("cognition/memory/sessions");
    std::fs::create_dir_all(&sessions)?;
    let summary = sessions.join(format!("{}.md", &hash[..32]));
    std::fs::write(&summary, "Summary of the new chat")?;
    let archived = s.gw.delete(&format!("/sessions/{a}")).await?;
    assert_eq!(archived.status, 200, "{archived:?}");
    assert!(summary.exists(), "the living chat lost its context");
    receipt(&s, &a)?;
    s.finish().await
}

#[tokio::test]
async fn purge_of_a_general_archive_keeps_general() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = remembering("PURGE-GENERAL").await?;
    let (old, new) = (needle(), needle());
    run(&s, "general", &old, json!([]), &format!("Reply {old}")).await?;
    text_complete(&s.sandbox.data, 1).await?;
    let (old_posted, new_posted) = (needle(), needle());
    seed_posted(&s, &old_posted)?;
    let cleared =
        s.gw.post("/sessions/general/clear", json!({"title":"Saved"}))
            .await?;
    assert_eq!(cleared.status, 200, "{cleared:?}");
    let archive = cleared.data()["archived_session"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    run(&s, "general", &new, json!([]), &format!("Reply {new}")).await?;
    text_complete(&s.sandbox.data, 2).await?;
    visit(&s, "general", &format!("Visit {new}")).await?;
    seed_posted(&s, &new_posted)?;
    let turns = s.gw.turns("general").await?;
    s.agent.terminate().await?;
    let data = s.sandbox.data.clone();
    assert_ne!(holders(&data, &old)?, [] as [PathBuf; 0]);
    s.gw = s.agent.start_again().await?;
    delete(&s, &archive).await?;
    purged(&s, &archive).await?;
    assert_eq!(s.gw.turns("general").await?, turns);
    assert!(visited(&s).await?.contains(&new));
    s.agent.terminate().await?;
    assert_eq!(holders(&data, &old)?, [] as [PathBuf; 0]);
    assert_eq!(holders(&data, &old_posted)?, [] as [PathBuf; 0]);
    assert_eq!(posted_rows(&s, &new_posted)?, [1, 1, 1]);
    let kept = holders(&data, &new)?;
    for place in [APP, BTCC, CONVERSATIONS, "cognition/memory/generations/"] {
        assert!(
            kept.iter()
                .any(|path| path.to_string_lossy().starts_with(place)),
            "General lost its text in {place}: {kept:#?}"
        );
    }
    s.gw = s.agent.start_again().await?;
    s.finish().await
}
