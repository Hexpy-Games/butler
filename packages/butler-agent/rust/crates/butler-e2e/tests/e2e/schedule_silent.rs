#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test assertions")]

use crate::chats_initiated::support::{clock, create, runs, setup};
use butler_e2e::e2e::{
    HarnessError,
    cassette::ResponseRecord,
    chatgpt_wire::functions,
    matching,
    scenario::{Scenario, turn_timeout},
};
use serde_json::{Value, json};
use std::time::Duration;

#[path = "connectors/stub.rs"]
mod wire;

const NOW: &str = "2026-10-27T12:00:00.000Z";
const DUE: &str = "2026-10-27T12:01:00.000Z";
const FIRED: &str = "2026-10-27T12:02:00.000Z";
const PROMPT: &str = "Check the inbox summary and report only new entries.";
const QUIET_REPLY: &str = "I checked the inbox summary.";
const VISIBLE_REPLY: &str = "There is nothing new.";
const FOLLOW_UP: &str = "What did I ask you to remember?";
const EARLIER: &str = "Remember that the review is on Thursday.";

fn respond(body: &Value) -> Option<ResponseRecord> {
    let key = matching::key("/v1/responses", body, &Default::default());
    let input = body["input"].as_array()?;
    let output = |id: &str| {
        input
            .iter()
            .find(|item| item["type"] == "function_call_output" && item["call_id"] == id)
            .and_then(|item| serde_json::from_str::<Value>(item["output"].as_str()?).ok())
    };
    let item = |id: &str, name: &str, args: Value| {
        let (name, args) = if functions(body).any(|tool| tool["name"] == name) {
            (name, args)
        } else {
            (
                "tool_call",
                json!({"id":format!("native:{name}"),"arguments":args}),
            )
        };
        json!({"type":"function_call","id":id,"call_id":id,
            "name":name,"arguments":args.to_string(),"status":"completed"})
    };
    let call = |id: &str, name: &str, args: Value| wire::response(&item(id, name, args));
    let read = |command| {
        item(
            "sq-command",
            "run_command",
            json!({
                "command":command,"summary":"Check entries","state_effect":"read_only"
            }),
        )
    };
    let mutation = || {
        call(
            "sq-command",
            "run_command",
            json!({
                "command":"echo checked > schedule-check.txt","summary":"Update check file","state_effect":"mutation"
            }),
        )
    };
    let quiet = || call("sq-quiet", "end_quietly", json!({}));
    let start = || {
        call(
            "sq-start",
            "start_work",
            json!({"objective":"Check the review status"}),
        )
    };
    let command_done = output("sq-command").is_some();
    let quiet_done = output("sq-quiet").is_some();
    let work = output("sq-start");
    match key.user_request.as_str() {
        PROMPT if !command_done => return Some(wire::response(&read("exit 0"))),
        "Fail before quiet." if !command_done => return Some(wire::response(&read("exit 1"))),
        "Fail after quiet." if quiet_done && !command_done => {
            return Some(wire::response(&read("exit 1")));
        }
        "Look after quiet." if quiet_done && !command_done => {
            return Some(wire::response(&read("exit 0")));
        }
        "Look with quiet." if !quiet_done => {
            return Some(wire::responses(&[
                read("exit 0"),
                item("sq-quiet", "end_quietly", json!({})),
            ]));
        }
        "Run a mutation." | "Refuse a mutation." if !command_done => return Some(mutation()),
        "Run without an effect." if !command_done => {
            return Some(call(
                "sq-command",
                "run_command",
                json!({"command":"exit 0","summary":"Check entries"}),
            ));
        }
        "Call an unknown tool." if output("sq-unknown").is_none() => {
            return Some(wire::response(&json!({
                "type":"function_call","id":"sq-unknown","call_id":"sq-unknown",
                "name":"unregistered_schedule_tool","arguments":"{}","status":"completed"
            })));
        }
        "Read two files." if output("sq-read").is_none() => {
            return Some(call(
                "sq-read",
                "read_file",
                json!({"requests":[{"path":"present.txt"},{"path":"missing.txt"}]}),
            ));
        }
        "Reject invalid arguments." if output("sq-invalid").is_none() => {
            return Some(call("sq-invalid", "tool_call", json!({})));
        }
        "Leave Work blocked." | "Complete Work." if work.is_none() => return Some(start()),
        "Leave Work blocked." | "Complete Work."
            if quiet_done && output("sq-dispose").is_none() =>
        {
            let work = work.as_ref()?;
            let id = work
                .pointer("/output/work/work_id")
                .or_else(|| work.pointer("/work/work_id"))?;
            let args = if key.user_request == "Leave Work blocked." {
                json!({
                    "work_id":id,"disposition":"blocked","summary":"Review check pending",
                    "next_condition":"Review status is available","remaining_actions":["Check review status"],
                    "action_updates":[],"followups":[]
                })
            } else {
                json!({
                    "work_id":id,"disposition":"completed","summary":"Review checked"
                })
            };
            return Some(call("sq-dispose", "record_work_disposition", args));
        }
        _ => {}
    }
    let reply = match key.user_request.as_str() {
        EARLIER | FOLLOW_UP => "The review is on Thursday.",
        "No quiet call." => VISIBLE_REPLY,
        _ if !quiet_done => return Some(quiet()),
        PROMPT | "Complete Work." => QUIET_REPLY,
        "Blank final."
            if body
                .to_string()
                .contains("Your previous response was empty.") =>
        {
            QUIET_REPLY
        }
        "Blank final." => "",
        _ => VISIBLE_REPLY,
    };
    Some(wire::response(
        &json!({"type":"message","id":"sq-answer","role":"assistant",
        "status":"completed","content":[{"type":"output_text","text":reply,"annotations":[]}]}),
    ))
}

async fn scheduled_turn(
    s: &Scenario,
    chat: &str,
    schedule: &str,
) -> Result<(String, Value), HarnessError> {
    let due = s.gw.post("/automations/dispatch-due", json!({})).await?;
    assert_eq!(due.status, 202, "{}", due.text);
    let timeout = Duration::from_secs(turn_timeout());
    let id = tokio::time::timeout(timeout, async {
        loop {
            let history = runs(s, schedule).await?;
            if let Some(id) = history.first().and_then(|run| run["turn_id"].as_str()) {
                return Ok::<_, HarnessError>(id.to_owned());
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("scheduled turn admitted")?;
    let turn = s.gw.wait_terminal(chat, &id, timeout).await?;
    Ok((id, turn))
}

#[tokio::test]
async fn a_run_with_nothing_to_tell_leaves_nothing() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, address) = setup("SQ-NOTHING", NOW).await?;
    s.provider()?.set_chat_responder(respond);
    let created =
        s.gw.post(
            "/sessions",
            json!({"kind":"chat","title":"Review schedule"}),
        )
        .await?;
    assert_eq!(created.status, 201, "{}", created.text);
    let chat = created.data()["session"]["id"].as_str().unwrap();
    let (earlier, turn) = s.turn(chat, EARLIER).await?;
    assert_eq!(turn["state"], "delivered");
    let read =
        s.gw.post(&format!("/sessions/{chat}/read"), json!({}))
            .await?;
    assert_eq!(read.status, 200, "{}", read.text);
    create(&s, "review", chat, DUE).await?;
    let patch =
        s.gw.patch(
            "/automations/review",
            json!({"prompt_body":PROMPT,"access_mode":"full_access"}),
        )
        .await?;
    assert_eq!(patch.status, 200, "{}", patch.text);
    let sessions = s.gw.get("/sessions").await?;
    let before = sessions.data()["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == chat)
        .unwrap();
    assert_eq!(before["unread"], false);

    clock(&address, FIRED).await?;
    let (id, turn) = scheduled_turn(&s, chat, "review").await?;
    assert_eq!(turn["state"], "delivered");
    assert_eq!(turn["quiet"], true);
    assert!(
        !s.gw
            .messages(chat)
            .await?
            .iter()
            .any(|message| message["turn_id"] == id)
    );
    let events = s.gw.events_since(0).await?;
    assert!(!events.iter().any(|event| {
        (event["turn_id"] == id
            && event["type"]
                .as_str()
                .is_some_and(|kind| kind.starts_with("message.")))
            || event["payload"]["message"]["turn_id"] == id
    }));
    let view =
        s.gw.get(&format!("/session-view?session_id={chat}"))
            .await?;
    let export =
        s.gw.get(&format!("/transcript-export?session_id={chat}"))
            .await?;
    assert_eq!(view.status, 200, "{}", view.text);
    assert_eq!(export.status, 200, "{}", export.text);
    for content in [serde_json::to_string(&events)?, view.text, export.text] {
        assert!(!content.contains(PROMPT), "{content}");
        assert!(!content.contains(QUIET_REPLY), "{content}");
    }
    let sessions = s.gw.get("/sessions").await?;
    let after = sessions.data()["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == chat)
        .unwrap();
    assert_eq!(after["unread"], false);
    assert_eq!(after["last_activity_at"], before["last_activity_at"]);
    let history = runs(&s, "review").await?;
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["turn_id"], id);
    assert_eq!(history[0]["state"], "succeeded");
    let schedule = s.gw.get("/automations/review").await?;
    assert_eq!(schedule.data()["automation"]["run_count"], 1);
    assert_eq!(schedule.data()["automation"]["last_run_state"], "succeeded");

    let before = s.provider()?.requests().len();
    let (later, turn) = s.turn(chat, FOLLOW_UP).await?;
    assert_eq!(turn["state"], "delivered");
    let requests = s.provider()?.requests_since(before);
    let request = requests
        .iter()
        .find(|body| matching::turn_prompt(body).contains(FOLLOW_UP))
        .unwrap();
    let request = request.to_string();
    assert!(request.contains(EARLIER));
    assert!(!request.contains(PROMPT));
    assert!(!request.contains(QUIET_REPLY));
    {
        use rusqlite::{Connection, OpenFlags};
        let db = Connection::open_with_flags(
            s.sandbox.data.join("runtime/conversation-store.sqlite"),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        for (turn, expected) in [(&earlier, false), (&id, true), (&later, false)] {
            assert_eq!(
                db.query_row(
                    "SELECT silent FROM conversation_turns WHERE id=?1",
                    [turn],
                    |row| row.get::<_, bool>(0)
                )?,
                expected
            );
        }
    }
    s.finish().await
}

#[tokio::test]
async fn a_run_with_something_to_show_keeps_its_reply() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, address) = setup("SQ-SOMETHING", NOW).await?;
    s.provider()?.set_chat_responder(respond);
    let chat = "general";
    std::fs::write(s.sandbox.chat_folder(chat)?.join("present.txt"), "Present")?;
    for (index, (prompt, quiet, code)) in [
        (
            "Fail before quiet.",
            false,
            Some("run_has_something_to_show"),
        ),
        ("Fail after quiet.", false, None),
        (
            "Look after quiet.",
            false,
            Some("Any later call except recording Work"),
        ),
        ("Look with quiet.", false, Some("results_not_read")),
        ("Run a mutation.", false, Some("run_has_something_to_show")),
        (
            "Run without an effect.",
            false,
            Some("run_has_something_to_show"),
        ),
        ("Read two files.", false, Some("run_has_something_to_show")),
        (
            "Reject invalid arguments.",
            false,
            Some("run_has_something_to_show"),
        ),
        (
            "Leave Work blocked.",
            false,
            Some("Any later call except recording Work"),
        ),
        ("No quiet call.", false, None),
        ("Blank final.", true, Some("previous response was empty")),
        ("Run now.", false, Some("not_a_scheduled_run")),
        ("Ordinary turn.", false, Some("not_a_scheduled_run")),
        (
            "Complete Work.",
            true,
            Some("Any later call except recording Work"),
        ),
        (
            "Call an unknown tool.",
            false,
            Some("run_has_something_to_show"),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let before = s.provider()?.requests().len();
        let (id, turn) = if prompt == "Ordinary turn." {
            s.turn(chat, prompt).await?
        } else {
            let schedule = format!("review-{index}");
            let due = format!("2026-10-27T12:{:02}:00.000Z", index * 2 + 1);
            create(&s, &schedule, chat, &due).await?;
            let patch =
                s.gw.patch(
                    &format!("/automations/{schedule}"),
                    json!({"prompt_body":prompt,"access_mode":"full_access"}),
                )
                .await?;
            assert_eq!(patch.status, 200, "{}", patch.text);
            if prompt == "Run now." {
                let run =
                    s.gw.post(&format!("/automations/{schedule}/run"), json!({}))
                        .await?;
                assert_eq!(run.status, 202, "{}", run.text);
                let id = run.data()["run"]["turn_id"].as_str().unwrap().to_owned();
                let turn =
                    s.gw.wait_terminal(chat, &id, Duration::from_secs(turn_timeout()))
                        .await?;
                let pause =
                    s.gw.patch(
                        &format!("/automations/{schedule}"),
                        json!({"state":"paused"}),
                    )
                    .await?;
                assert_eq!(pause.status, 200, "{}", pause.text);
                (id, turn)
            } else {
                clock(
                    &address,
                    &format!("2026-10-27T12:{:02}:00.000Z", index * 2 + 2),
                )
                .await?;
                scheduled_turn(&s, chat, &schedule).await?
            }
        };
        assert_eq!(turn["state"], "delivered", "{prompt}");
        let messages = s.gw.messages(chat).await?;
        let assistant: Vec<_> = messages
            .iter()
            .filter(|m| m["turn_id"] == id && m["role"] == "assistant")
            .collect();
        assert_eq!(
            assistant.len(),
            usize::from(!quiet),
            "{prompt}: {assistant:?}"
        );
        for message in assistant {
            assert_eq!(message["turn_started_at"], turn["created_at"], "{prompt}");
        }
        if quiet {
            assert_eq!(turn["quiet"], true, "{prompt}");
        }
        if let Some(code) = code {
            assert!(
                s.provider()?
                    .requests_since(before)
                    .iter()
                    .any(|request| request.to_string().contains(code)),
                "{prompt}"
            );
        }
    }
    s.finish().await
}

#[tokio::test]
async fn a_blocked_permission_keeps_the_reply() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, address) = setup("SQ-BLOCKED", NOW).await?;
    s.provider()?.set_chat_responder(respond);
    create(&s, "review", "general", DUE).await?;
    let patch =
        s.gw.patch(
            "/automations/review",
            json!({"prompt_body":"Refuse a mutation.","access_mode":"ask_except_reads"}),
        )
        .await?;
    assert_eq!(patch.status, 200, "{}", patch.text);
    clock(&address, FIRED).await?;
    let (id, turn) = scheduled_turn(&s, "general", "review").await?;
    assert_eq!(turn["state"], "delivered");
    assert!(
        s.gw.messages("general").await?.iter().any(|m| {
            m["turn_id"] == id && m["role"] == "assistant" && m["text"] == VISIBLE_REPLY
        })
    );
    let requests = s.provider()?.requests();
    for code in ["schedule_permission_required", "run_has_something_to_show"] {
        assert!(
            requests
                .iter()
                .any(|request| request.to_string().contains(code)),
            "{code}"
        );
    }
    s.finish().await
}
