//! Nightly feedback over the conversation and BTCC stores.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "E2E assertions"
)]

use std::{
    fs,
    path::{Path, PathBuf},
};

use butler_e2e::e2e::{
    HarnessError, cassette::ResponseRecord, provider::title_response, scenario::Scenario,
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

use crate::memory_patterns::{run, setup};
use crate::memory_scripts::{responder, task};

pub(crate) fn feedback(s: &Scenario) -> PathBuf {
    s.sandbox.data.join("cognition/feedback")
}

pub(crate) fn json(path: &Path) -> Value {
    let bytes = fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

pub(super) fn lines(path: &Path) -> Vec<Value> {
    let text =
        fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    text.lines()
        .map(|line| {
            serde_json::from_str(line).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        })
        .collect()
}

fn tasks(s: &Scenario, name: &str) -> Result<usize, HarnessError> {
    Ok(s.provider()?
        .requests()
        .iter()
        .map(task)
        .filter(|t| t["task"] == name)
        .count())
}

fn seed_chat(s: &Scenario) -> Result<(), HarnessError> {
    let db =
        butler_platform::sqlite::open(s.sandbox.data.join("runtime/conversation-store.sqlite"))?;
    db.execute_batch(
        "INSERT INTO conversation_sessions(id,project_id,gateway_origin,created_at,updated_at,status,schema_version)
         VALUES('fb-session',NULL,'app','2026-10-25T09:00:00.000Z','2026-10-25T09:00:00.000Z','active',6);
         INSERT INTO conversation_turns(id,session_id,seq,actor,status,started_at,completed_at) VALUES
         ('fb-turn-1','fb-session',1,'user','complete','2026-10-25T10:00:00.000Z','2026-10-25T10:01:00.000Z'),
         ('fb-turn-2','fb-session',2,'user','complete','2026-10-26T01:00:00.000Z','2026-10-26T01:01:00.000Z');
         INSERT INTO conversation_messages(id,session_id,turn_id,seq,role,status,visibility,provenance,created_at,origin_kind) VALUES
         ('fb-ask','fb-session','fb-turn-1',1,'user','complete','user','trusted','2026-10-25T10:00:00.000Z','user_input'),
         ('fb-answer','fb-session','fb-turn-1',2,'assistant','complete','user','trusted','2026-10-25T10:01:00.000Z','assistant_public'),
         ('fb-next','fb-session','fb-turn-2',3,'user','complete','user','trusted','2026-10-26T01:00:00.000Z','user_input');",
    )?;
    for (id, text) in [
        ("fb-ask", "Summarize report.md as a PDF."),
        ("fb-answer", "Here is the summary as text."),
        ("fb-next", "No, I asked for the PDF file."),
    ] {
        db.execute(
            "INSERT INTO conversation_parts(id,message_id,part_index,kind,content_json,status)
             VALUES(?1,?2,0,'text',?3,'complete')",
            params![format!("{id}-text"), id, json!({"text":text}).to_string()],
        )?;
    }
    let btcc = Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    btcc.execute_batch(
        r#"INSERT INTO btcc_turns(turn_id,session_id,inbox_id,trigger_key,original_message_id,original_message,admission_snapshot_ref,model_selection_json,context_json,semantic_state,revision,execution_fence)
           VALUES('fb-turn-1','fb-btcc','fb-turn-1','fb-turn-1','fb-turn-1','Summarize report.md as a PDF.','fixture','{}','{}','delivered',1,1);
           INSERT INTO btcc_guided_tool_calls(call_id,turn_id,tool_name,raw_arguments,arguments_json,status,result_json,started_at,finished_at) VALUES
           ('call-fb-read','fb-turn-1','read_file','{}','{"requests":[{"path":"/work/report.md"}]}','completed','{"ok":true}','2026-10-25T10:00:10.000Z','2026-10-25T10:00:11.000Z'),
           ('call-fb-pdf','fb-turn-1','run_command','{}','{"command":"/usr/local/bin/pandoc report.md -o report.pdf"}','completed','{"ok":false,"error":{"code":"command_failed"}}','2026-10-25T10:00:20.000Z','2026-10-25T10:00:21.000Z');"#,
    )?;
    Ok(())
}

pub(super) fn stage1_reply(request: &Value) -> Option<ResponseRecord> {
    let input = task(request);
    if input["task"] != "feedback_work_records" {
        return responder(request);
    }
    let record = &input["records"][0];
    let failed = record["steps"]
        .as_array()?
        .iter()
        .find(|step| step["ok"] == false)?;
    let reply = json!({"records": [{
        "bundle": record["bundle"],
        "asked": "Summarize a document",
        "how": "Read a file and ran a command",
        "next_is_correction": true,
        "failures": [{
            "did": "Converting to PDF failed and a text summary was sent",
            "needed": "the PDF file",
            "tool_or_delivery": true,
            "from_now_on": false,
            "evidence": "R",
            "call_id": failed["call_id"],
            "message_id": null,
        }],
    }]});
    Some(title_response(&reply.to_string()))
}

fn garbage_reply(request: &Value) -> Option<ResponseRecord> {
    if task(request)["task"] == "feedback_work_records" {
        Some(title_response("I could not do that."))
    } else {
        responder(request)
    }
}

pub(super) fn stage2_reply(request: &Value) -> Option<ResponseRecord> {
    let input = task(request);
    if input["task"] != "feedback_lessons" {
        return responder(request);
    }
    let failures = input["failures"].as_array()?;
    let first = failures.first()?;
    let other = failures
        .iter()
        .find(|line| line["conversation"] != first["conversation"])?;
    let reply = json!({"edits": [{
        "op": "add",
        "when": "When a requested file format cannot be produced",
        "do": "Say which step failed and offer another way to get the format",
        "example": "Converting to PDF failed",
        "ids": [first["id"], other["id"]],
        "from_now_on": false,
    }]});
    Some(title_response(&reply.to_string()))
}

pub(super) fn seed_work(s: &Scenario) -> Result<(), HarnessError> {
    let dir = feedback(s).join("work/general");
    fs::create_dir_all(&dir)?;
    let failure = json!({
        "did": "Sent a text summary", "needed": "the PDF file", "tool_or_delivery": false,
        "from_now_on": false, "evidence": "U", "call_id": null, "message_id": "m-next",
        "tool": null, "code": null, "target_kind": null, "routed": null,
    });
    let mut records = String::new();
    for (id, conversation, request) in [
        ("r-seed-one", "c-one", "m-one"),
        ("r-seed-two", "c-two", "m-two"),
    ] {
        let record = json!({
            "v": 1, "id": id, "date": "2026-10-20", "request": request, "conversation": conversation,
            "asked": "Summarize a document", "how": "Sent a text summary",
            "next_message": "present", "next_is_correction": true, "failures": vec![&failure; 10],
            "counts": {"rounds": 0, "tool_calls": 0, "failed_calls": 0, "duration_ms": 0},
        });
        records.push_str(&record.to_string());
        records.push('\n');
    }
    fs::write(dir.join("2026-10.jsonl"), records)?;
    Ok(())
}

#[tokio::test]
async fn feedback_night_records_a_corrected_chat_and_its_failed_call() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("FEEDBACK-RECORD").await?;
    s.provider()?.set_chat_responder(stage1_reply);
    seed_chat(&s)?;
    run(&s).await?;

    assert_eq!(tasks(&s, "feedback_work_records")?, 1);
    let input = s
        .provider()?
        .requests()
        .iter()
        .map(task)
        .find(|input| input["task"] == "feedback_work_records")
        .unwrap();
    let bundle = &input["records"][0];
    let steps = bundle["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 2);
    let failed = steps.iter().find(|step| step["ok"] == false).unwrap();
    assert_eq!(
        *failed,
        json!({
            "call_id": "call-fb-pdf", "tool": "run_command", "target": "pandoc",
            "ok": false, "code": "command_failed",
        })
    );
    let success = steps.iter().find(|step| step["ok"] == true).unwrap();
    assert_eq!(success["target"], "md");
    assert_eq!(bundle["next"]["message_id"], "fb-next");

    let root = feedback(&s);
    let work = lines(&root.join("work/general/2026-10.jsonl"));
    assert_eq!(work.len(), 1);
    let record = &work[0];
    assert_eq!(record["date"], "2026-10-25");
    assert_eq!(record["request"], "fb-ask");
    assert_eq!(record["next_message"], "present");
    assert_eq!(record["next_is_correction"], true);
    assert_eq!(record["counts"]["rounds"], 0);
    assert_eq!(record["counts"]["tool_calls"], 2);
    assert_eq!(record["counts"]["failed_calls"], 1);
    let failure = &record["failures"][0];
    assert_eq!(failure["call_id"], "call-fb-pdf");
    assert_eq!(failure["tool"], "run_command");
    assert_eq!(failure["code"], "command_failed");
    assert_eq!(failure["target_kind"], "pandoc");
    assert_eq!(failure["routed"], "fix");
    assert_eq!(
        json(&root.join("fix-list.json"))["items"],
        json!([{
            "tool": "run_command", "code": "command_failed", "count": 1,
            "first": "2026-10-25", "last": "2026-10-25", "status": "open",
        }])
    );
    let counts = json(&root.join("counts.json"));
    let night = counts["nights"].as_array().unwrap().last().unwrap();
    assert_eq!(night["night"], "2026-10-25");
    assert_eq!(night["status"], "ok");
    assert_eq!(night["model_calls"], 1);
    assert_eq!(night["records"], 1);
    s.finish().await
}

#[tokio::test]
async fn feedback_night_activates_a_lesson_seen_in_two_conversations() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("FEEDBACK-LESSON").await?;
    s.provider()?.set_chat_responder(stage2_reply);
    seed_work(&s)?;
    run(&s).await?;

    assert_eq!(tasks(&s, "feedback_work_records")?, 0);
    assert_eq!(tasks(&s, "feedback_lessons")?, 1);
    let input = s
        .provider()?
        .requests()
        .iter()
        .map(task)
        .find(|input| input["task"] == "feedback_lessons")
        .unwrap();
    assert_eq!(input["failures"].as_array().unwrap().len(), 20);
    let root = feedback(&s);
    let lessons = json(&root.join("lessons/general.json"));
    assert_eq!(lessons["scope"], "general");
    assert_eq!(lessons["through"], "2026-10-20");
    let items = lessons["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    let lesson = &items[0];
    assert_eq!(lesson["state"], "active");
    assert_eq!(lesson["arm"], "none");
    assert_eq!(lesson["situations"], 2);
    assert_eq!(lesson["from_now_on"], false);
    let evidence = lesson["evidence"].as_array().unwrap();
    assert_eq!(evidence.len(), 2);
    assert_eq!(evidence[0]["conversation"], "c-one");
    assert_eq!(evidence[1]["conversation"], "c-two");
    let events = lines(&root.join("events/2026-10.jsonl"));
    assert!(events.iter().any(|event| event["lesson"] == lesson["id"]
        && event["type"] == "created"
        && event["actor"] == "model"));
    assert!(events.iter().any(|event| event["lesson"] == lesson["id"]
        && event["type"] == "activated"
        && event["actor"] == "runtime"
        && event["arm"] == "none"));
    let counts = json(&root.join("counts.json"));
    let night = counts["nights"].as_array().unwrap().last().unwrap();
    assert_eq!(night["status"], "ok");
    assert_eq!(night["model_calls"], 1);
    assert_eq!(night["candidates"], 1);
    assert_eq!(night["activated"], 1);
    s.finish().await
}

#[tokio::test]
async fn feedback_night_failure_leaves_the_cycle_intact() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("FEEDBACK-GARBAGE").await?;
    s.provider()?.set_chat_responder(garbage_reply);
    seed_chat(&s)?;
    run(&s).await?;

    assert_eq!(tasks(&s, "feedback_work_records")?, 1);
    let state = json(
        &s.sandbox
            .data
            .join("state/scheduler/consolidation-cycle.json"),
    );
    assert_eq!(state["status"], "ok");
    assert!(state.get("message").is_none());
    let summary = lines(
        &s.sandbox
            .data
            .join("cognition/consolidation/run-summary.jsonl"),
    );
    assert_eq!(summary.last().unwrap()["status"], "ok");
    let root = feedback(&s);
    assert!(!root.join("work/general/2026-10.jsonl").exists());
    assert!(!root.join("fix-list.json").exists());
    let counts = json(&root.join("counts.json"));
    let night = counts["nights"].as_array().unwrap().last().unwrap();
    assert_eq!(night["status"], "failed:stage1_reply_invalid");
    assert_eq!(night["records"], 0);
    s.finish().await
}

#[tokio::test]
async fn feedback_switch_off_writes_nothing() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("FEEDBACK-OFF").await?;
    seed_chat(&s)?;
    let config = s.sandbox.data.join("butler.config.json");
    let mut value = if config.exists() {
        json(&config)
    } else {
        json!({})
    };
    value["cognition"]["feedbackLoop"]["enabled"] = json!(false);
    fs::write(config, serde_json::to_vec(&value)?)?;
    run(&s).await?;

    assert!(!feedback(&s).exists());
    assert_eq!(tasks(&s, "feedback_work_records")?, 0);
    s.finish().await
}
