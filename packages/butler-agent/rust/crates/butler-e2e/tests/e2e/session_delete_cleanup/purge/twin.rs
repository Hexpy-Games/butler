//! Two chats with the same kinds of history, and what one is read back through.
use super::chat;
use super::script::{instruct, run};
use super::support::*;
use crate::memory_stubs::{text_complete, vectors_complete};
use butler_e2e::e2e::{HarnessError, gateway::Reply, scenario::Scenario, security::AdminClient};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

pub(super) async fn visit(s: &Scenario, chat: &str, title: &str) -> Result<(), HarnessError> {
    let admin = AdminClient::new(s.gw.clone(), s.agent.launch.admin_credential().unwrap());
    let visit = json!({"url":format!("https://example.com/{}", needle()),"title":title,
        "favicon":"https://example.com/icon.png","visitedAt":"2026-10-10T01:00:00Z",
        "transition":"link","tabKind":"conversation","conversationId":chat,
        "butlerDriven":true,"source":"butler"});
    let reply = admin
        .send(
            reqwest::Method::POST,
            "/internal/browser-host/visits",
            Some(json!({"visits":[visit]})),
            &[],
        )
        .await?;
    assert_eq!(reply.status, 200, "{reply:?}");
    Ok(())
}

pub(super) async fn visited(s: &Scenario) -> Result<String, HarnessError> {
    let reply: Reply = s.gw.get("/browser-history").await?;
    assert_eq!(reply.status, 200, "{reply:?}");
    Ok(reply.data()["items"].to_string())
}

/// A turn whose tool arguments and results are large and hold `needle`.
pub(super) async fn work(s: &Scenario, chat: &str, needle: &str) -> Result<(), HarnessError> {
    let steps = json!([
        ["write_file", {"path":format!("notes/{needle}.txt"),
            "content":format!("{needle} note\n").repeat(150),"create_parents":true}],
        ["run_command", {"summary":needle,
            "command":format!("i=0; while [ $i -lt 300 ]; do echo {needle} row $i; i=$((i+1)); done")}],
        ["update_todo_list", {"title":needle,
            "todos":[{"content":needle,"active_form":needle,"status":"pending"}]}],
    ]);
    run(s, chat, needle, steps, &format!("Reply {needle}")).await?;
    Ok(())
}

/// Loads the embedding worker, then waits for every vector of `turns` turns.
pub(super) async fn embedded(s: &Scenario, turns: u64) -> Result<(), HarnessError> {
    text_complete(&s.sandbox.data, turns).await?;
    let recall = json!([["recall_memory", {"cue":"row","include_vector":true}]]);
    run(s, "general", "warm up", recall, "Recalled.").await?;
    vectors_complete(&s.sandbox.data, turns).await
}

pub(super) async fn instructions(s: &Scenario) -> Result<String, HarnessError> {
    let reply = s.gw.get("/memory/instructions").await?;
    assert_eq!(reply.status, 200, "{reply:?}");
    Ok(reply.data()["instructions"].to_string())
}

pub(super) async fn usage(s: &Scenario) -> Result<Value, HarnessError> {
    let reply = s.gw.get("/usage-monitor?since_hours=24").await?;
    assert_eq!(reply.status, 200, "{reply:?}");
    let data = reply.data();
    Ok(json!({"model":data["model"],"tools":data["tools"]}))
}

/// A session view without what depends on when it is read: signed links,
/// cursor tokens and the event log's position, which maintenance moves.
pub(super) fn lasting_view(mut view: Value) -> Value {
    match &mut view {
        Value::Object(fields) => {
            for key in ["signed_url", "previous_cursor_token", "next_cursor_token"] {
                fields.remove(key);
            }
            if let Some(Value::Object(cursors)) = fields.get_mut("cursors") {
                cursors.remove("events");
            }
            for value in fields.values_mut() {
                *value = lasting_view(value.take());
            }
        }
        Value::Array(items) => {
            for value in items {
                *value = lasting_view(value.take());
            }
        }
        _ => {}
    }
    view
}

pub(super) struct Twins {
    pub(super) a: (String, String),
    pub(super) b: (String, String),
    /// Instructions A gave that apply to every chat.
    pub(super) lasting: [String; 2],
}

pub(super) async fn twins(s: &Scenario) -> Result<Twins, HarnessError> {
    let (a, b) = (needle(), needle());
    let lasting = [needle(), needle()];
    let chat_a = chat(s, &format!("Title {a}")).await?;
    let chat_b = chat(s, &format!("Title {b}")).await?;
    for (chat, needle) in [(&chat_a, &a), (&chat_b, &b)] {
        work(s, chat, needle).await?;
        let text = format!("Use {needle} style.");
        let corrected = format!("Use {needle} style, corrected.");
        instruct(s, chat, &text, "this chat", Some((&corrected, "this chat"))).await?;
        visit(s, chat, &format!("Visit {needle}")).await?;
    }
    let [always, changed] = &lasting;
    instruct(s, &chat_a, &format!("Use {always} style."), "always", None).await?;
    let text = format!("Use {changed} style.");
    let everywhere = format!("Use {changed} style everywhere.");
    instruct(
        s,
        &chat_a,
        &text,
        "this chat",
        Some((&everywhere, "always")),
    )
    .await?;
    // Text projection only: embedding the tool output of both chats on the CPU
    // outlasts the helper's bound, and case 2 covers the vectors.
    text_complete(&s.sandbox.data, 9).await?;
    Ok(Twins {
        a: (chat_a, a),
        b: (chat_b, b),
        lasting,
    })
}

/// A failed tool use of `chat` as older versions logged it: its arguments and
/// error hold `needle`. Written while the agent is stopped.
pub(super) fn seed_tool_use(s: &Scenario, chat: &str, needle: &str) -> Result<(), HarnessError> {
    let hint = chat_keys(s, chat)?.swap_remove(1);
    let name = hint.replace('/', "_");
    let path = s.sandbox.data.join(format!("transcripts/{name}.jsonl"));
    let mut text = std::fs::read_to_string(&path)?;
    let last: Value = serde_json::from_str(text.lines().last().unwrap_or_default())?;
    for (kind, payload) in [
        ("tool_call", json!({"name":TOOL,"args":{"query":needle}})),
        (
            "tool_result",
            json!({"name":TOOL,"ok":false,"error":needle}),
        ),
    ] {
        let event = json!({"eventId":needle,"sessionId":hint,"kind":kind,
            "timestamp":last["timestamp"],"payload":payload});
        text.push_str(&format!("{event}\n"));
    }
    std::fs::write(path, text)?;
    Ok(())
}

/// A tool no other part of the test runs.
pub(super) const TOOL: &str = "purge_probe";

/// What the desktop app, the inbound queue and a proposal keep for a chat.
/// Written while the agent is stopped.
pub(super) fn seed_leftovers(s: &Scenario, chat: &str, needle: &str) -> Result<(), HarnessError> {
    let data = &s.sandbox.data;
    let hint = chat_keys(s, chat)?.swap_remove(1);
    let settled = data.join("runtime/inbound-events/processed");
    std::fs::create_dir_all(&settled)?;
    let event = json!({"envelope":{"text":needle,"routingHints":{"sessionId":hint}}});
    std::fs::write(
        settled.join(format!("{needle}.json.withdrawn")),
        event.to_string(),
    )?;
    let drafts = data.join("app/composer-drafts");
    std::fs::create_dir_all(&drafts)?;
    std::fs::write(
        drafts.join(format!("{:x}.json", Sha256::digest(chat.as_bytes()))),
        json!({"session_id":chat,"text":needle}).to_string(),
    )?;
    open(s, APP)?.execute(
        "INSERT INTO app_initiated_messages(id,chat_id,kind,source_key,text,payload_json,state,\
         created_at) VALUES(?2,?1,'pattern_proposal',?2,?2,'{}','posted','2026-01-01T00:00:00.000Z')",
        [chat, needle],
    )?;
    Ok(())
}

pub(super) fn assert_stored(holders: &[PathBuf]) {
    for place in [
        APP,
        BTCC,
        CONVERSATIONS,
        "cognition/memory/generations/",
        "cognition/memory/rules/",
        "artifacts/tool-output/",
        "transcripts/",
        "todos/",
        "work-streams/",
        "runtime/inbound-events/",
        "app/composer-drafts/",
    ] {
        assert!(
            holders
                .iter()
                .any(|path| path.to_string_lossy().starts_with(place)),
            "the scan saw nothing under {place}: {holders:#?}"
        );
    }
}

/// The stores among `paths`: whether a `-wal` file exists depends on when the
/// last checkpoint ran.
pub(super) fn stores(paths: &[PathBuf]) -> BTreeSet<String> {
    paths
        .iter()
        .map(|path| path.to_string_lossy().trim_end_matches("-wal").to_owned())
        .collect()
}

/// [`chat_rows`] without what background maintenance removes from any finished
/// turn: replayed progress events and acceptance reclaim marks.
pub(super) fn lasting_rows(
    s: &Scenario,
    keys: &[String],
) -> Result<Vec<BTreeMap<String, i64>>, HarnessError> {
    let mut rows = chat_rows(s, keys)?;
    for store in &mut rows {
        store.remove("events");
        store.remove("agent_acceptance_reclaims");
    }
    Ok(rows)
}

/// A message Butler posted in General outside any turn, as its outbox keeps it.
pub(super) fn seed_posted(s: &Scenario, text: &str) -> Result<(), HarnessError> {
    let db = open(s, APP)?;
    let at = "2026-01-01T00:00:00.000Z";
    db.execute(
        "INSERT INTO messages(id,chat_id,role,text,status,created_at,updated_at,retryable) \
         VALUES(?1,'general','assistant',?1,'delivered',?2,?2,0)",
        [text, at],
    )?;
    db.execute(
        "INSERT INTO app_initiated_messages(id,chat_id,kind,source_key,text,payload_json,state,\
         message_id,created_at) VALUES(?1,'general','pattern_proposal',?1,?1,'{}','posted',?1,?2)",
        [text, at],
    )?;
    let payload = json!({"message":{"id":text,"chat_id":"general","text":text}}).to_string();
    db.execute(
        "INSERT INTO events(type,payload_json,created_at) VALUES('message.created',?1,?2)",
        [payload.as_str(), at],
    )?;
    Ok(())
}

/// Rows of the posted message `text`: messages, the outbox and events.
pub(super) fn posted_rows(s: &Scenario, text: &str) -> Result<[i64; 3], HarnessError> {
    let db = open(s, APP)?;
    let count = |sql: &str| scalar(&db, sql, text);
    Ok([
        count("SELECT count(*) FROM messages WHERE id=?1")?,
        count("SELECT count(*) FROM app_initiated_messages WHERE message_id=?1")?,
        count("SELECT count(*) FROM events WHERE json_extract(payload_json,'$.message.id')=?1")?,
    ])
}
