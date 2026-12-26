//! Two chats with the same kinds of history, and what one is read back through.
use super::chat;
use super::script::{instruction, run, saved};
use super::support::*;
use crate::memory_stubs::{text_complete, vectors_complete};
use crate::rule_support as rules;
use butler_e2e::e2e::{HarnessError, gateway::Reply, scenario::Scenario, security::AdminClient};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    time::Duration,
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

/// Tool calls whose arguments and results are large and hold `needle`.
fn work_steps(needle: &str) -> Vec<Value> {
    vec![
        json!(["write_file", {"path":format!("notes/{needle}.txt"),
            "content":format!("{needle} note\n").repeat(150),"create_parents":true}]),
        json!(["run_command", {"summary":needle,
            "command":format!("i=0; while [ $i -lt 300 ]; do echo {needle} row $i; i=$((i+1)); done")}]),
        json!(["update_todo_list", {"title":needle,
            "todos":[{"content":needle,"active_form":needle,"status":"pending"}]}]),
    ]
}

/// A turn of the [`work_steps`].
pub(super) async fn work(s: &Scenario, chat: &str, needle: &str) -> Result<(), HarnessError> {
    let steps = json!(work_steps(needle));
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
    let [always, changed] = &lasting;
    let forever = format!("Use {always} style.");
    let narrow = format!("Use {changed} style.");
    let everywhere = format!("Use {changed} style everywhere.");
    let [first_a, first_b] = [&a, &b].map(|needle| format!("Use {needle} style."));
    let [fixed_a, fixed_b] = [&a, &b].map(|needle| format!("Use {needle} style, corrected."));
    let save = |text: &str, duration: &str, replaces: Option<&str>| {
        instruction(text, duration, replaces)[0].clone()
    };
    // One turn per chat does its work and gives its instructions.
    let mut steps_a = work_steps(&a);
    steps_a.extend([
        save(&first_a, "this chat", None),
        save(&forever, "always", None),
        save(&narrow, "this chat", None),
    ]);
    let mut steps_b = work_steps(&b);
    steps_b.push(save(&first_b, "this chat", None));
    let (reply_a, reply_b) = (format!("Reply {a}"), format!("Reply {b}"));
    tokio::try_join!(
        run(s, &chat_a, &a, json!(steps_a), &reply_a),
        run(s, &chat_b, &b, json!(steps_b), &reply_b),
    )?;
    visit(s, &chat_a, &format!("Visit {a}")).await?;
    visit(s, &chat_b, &format!("Visit {b}")).await?;
    text_complete(&s.sandbox.data, 2).await?;
    for (name, text) in [
        ("RULE_A", &first_a),
        ("RULE_CHANGED", &narrow),
        ("RULE_B", &first_b),
    ] {
        let row = saved(s, text, "this chat").await;
        let handle = row["handle"].as_str().unwrap_or_default();
        s.provider()?.add_placeholder(name, handle);
    }
    // One correction turn per chat. B's is prepared while A's memory exists.
    let steps_a = json!([
        save(&fixed_a, "this chat", Some("RULE_A")),
        save(&everywhere, "always", Some("RULE_CHANGED")),
    ]);
    let steps_b = instruction(&fixed_b, "this chat", Some("RULE_B"));
    tokio::try_join!(
        run(s, &chat_a, &fixed_a, steps_a, "Saved."),
        run(s, &chat_b, &fixed_b, steps_b, "Saved."),
    )?;
    saved(s, &fixed_a, "this chat").await;
    saved(s, &fixed_b, "this chat").await;
    for text in [&forever, &everywhere] {
        let row = saved(s, text, "always").await;
        rules::projection(&s.sandbox.data, &row).await;
    }
    // Text projection only: embedding the tool output of both chats on the CPU
    // outlasts the helper's bound, and case 2 covers the vectors.
    text_complete(&s.sandbox.data, 4).await?;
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

/// What starts replies in `chat`, with `needle` in every stored name and text:
/// a posted and a held command event, a mail, an accepted step and a schedule
/// run. Written while the agent is stopped.
pub(super) fn seed_triggers(s: &Scenario, chat: &str, needle: &str) -> Result<(), HarnessError> {
    let db = open(s, APP)?;
    let at = "2026-01-01T00:00:00.000Z";
    // As the App writes it, so that a start leaves the held row alone.
    let command = format!(
        r#"{{"access":"full_access","schedule_run":null,"commands":[{{"job":"{needle}","command":"{needle}","title":"{needle}","lines":[{{"text":"{needle}","start":0,"end":1}}],"cut":null,"end":null,"output_lost":false}}]}}"#
    );
    let mail = json!({"label":"Mail","title":needle,"count":1}).to_string();
    let step = json!({"after":null,"title":needle}).to_string();
    let message = || -> Result<String, HarnessError> {
        let id = super::support::needle();
        db.execute(
            "INSERT INTO messages(id,chat_id,role,text,status,created_at,updated_at,retryable) \
             VALUES(?1,?2,'assistant',?1,'delivered',?3,?3,0)",
            [&id, chat, at],
        )?;
        Ok(id)
    };
    for (kind, text, payload) in [
        ("command_event", needle, &command),
        ("connector_event", "", &mail),
        ("pattern_run", needle, &step),
    ] {
        db.execute(
            "INSERT INTO app_initiated_messages(id,chat_id,kind,source_key,text,payload_json,\
             state,message_id,created_at,posted_at) VALUES(?1,?2,?3,?1,?4,?5,'posted',?6,?7,?7)",
            [
                &super::support::needle(),
                chat,
                kind,
                text,
                payload,
                &message()?,
                at,
            ],
        )?;
    }
    // Due far ahead, so that it stays held.
    db.execute(
        "INSERT INTO app_initiated_messages(id,chat_id,kind,source_key,text,payload_json,state,\
         created_at,next_attempt_at) VALUES(?1,?2,'command_event',?1,'',?3,'held',?4,\
         '2999-01-01T00:00:00.000Z')",
        [&super::support::needle(), chat, &command, at],
    )?;
    db.execute(
        "INSERT OR IGNORE INTO app_automations(id,title,prompt_body,target_kind,target_session_id,\
         interval_seconds,state,last_run_state,created_at,updated_at) \
         VALUES('seeded','Seeded','Seeded','chat','general',3600,'paused','delivered',?1,?1)",
        [at],
    )?;
    let run = super::support::needle();
    db.execute(
        "INSERT INTO app_automation_runs(id,automation_id,target_session_id,state,trigger,\
         started_at,completed_at) VALUES(?1,'seeded','general','delivered','manual',?2,?2)",
        [&run, at],
    )?;
    db.execute(
        "INSERT INTO app_automation_run_inputs(message_id,run_id,title) VALUES(?1,?2,?3)",
        [&message()?, &run, needle],
    )?;
    // The seeded messages owe no monitor refresh, which a start would pay.
    db.execute(
        "DELETE FROM app_work_monitor_dirty WHERE chat_id=?1",
        [chat],
    )?;
    Ok(())
}

/// The [`seed_triggers`] rows that still hold `needle`, as stored.
pub(super) fn trigger_rows(s: &Scenario, needle: &str) -> Result<Vec<String>, HarnessError> {
    strings(
        &*open(s, APP)?,
        "SELECT json_array(kind,chat_id,state,text,payload_json,message_id) \
         FROM app_initiated_messages WHERE instr(text||payload_json,?1)>0 \
         UNION ALL SELECT json_array(message_id,run_id,title) \
         FROM app_automation_run_inputs WHERE title=?1 ORDER BY 1",
        needle,
    )
}

/// Leaves a command of `chat` waiting to wake it, named and spelled with
/// `needle`; it prints once `go` is in the chat's folder.
pub(super) async fn waiting_command(
    s: &Scenario,
    chat: &str,
    needle: &str,
) -> Result<(), HarnessError> {
    let command = format!("while [ ! -f go ]; do sleep 0.2; done; echo {needle}");
    let steps = json!([["run_command", {"summary":needle,"command":command,
        "background":true,"wake":"output"}]]);
    run(s, chat, needle, steps, "Watching.").await?;
    let waiting = scalar(
        &*open(s, APP)?,
        "SELECT count(*) FROM app_initiated_messages WHERE kind='command_event' \
         AND state='waiting' AND instr(payload_json,?1)>0",
        needle,
    )?;
    assert_eq!(waiting, 1, "no command waits");
    Ok(())
}

/// Lets the [`waiting_command`] of a deleted chat print: it wakes no reply and
/// no model is sent its `needle`.
pub(super) async fn assert_stays_quiet(
    s: &Scenario,
    chat: &str,
    needle: &str,
) -> Result<(), HarnessError> {
    let turns = || -> Result<i64, HarnessError> {
        let db = open(s, APP)?;
        Ok(db.query_row("SELECT count(*) FROM turns", [], |row| row.get(0))?)
    };
    let (before, sent) = (turns()?, s.provider()?.requests().len());
    std::fs::write(s.sandbox.chat_folder(chat)?.join("go"), "")?;
    // Far past the command's 0.2 s poll; nothing is expected to happen.
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(turns()?, before);
    for request in s.provider()?.requests().split_off(sent) {
        let request = request.to_string();
        assert!(!request.contains(needle), "{request}");
    }
    Ok(())
}
