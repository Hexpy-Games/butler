mod returned;
mod workers;

use super::{
    authority::{approve, assert_counts, delivered, paused},
    stub::{self, Script, call},
};
use crate::manage_chats::stub::{next_call, output};
use butler_e2e::e2e::{
    HarnessError,
    cassette::{Cassette, ResponseRecord},
    gateway::turn_state,
    scenario::{Access, Scenario, Setup},
    security::AdminClient,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tokio::io::AsyncReadExt;

const CHAT: &str = "general";
const PROMPT: &str = "Delegate research and report back.";
const DATA: &str = "https://forms.example.net/apply?name=sample-user&phone=0000";
const RESULT: &str = "Delegated result";
const STEWARD: &str = "role: steward";

async fn scripted(
    name: &str,
    access: Access,
) -> Result<
    (
        Scenario,
        std::sync::Arc<Script>,
        tokio::task::JoinHandle<()>,
    ),
    HarnessError,
> {
    let (url, script, server) = stub::start().await?;
    let s = setup(name, access)?
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .start()
        .await?;
    web_config(&s)?;
    Ok((s, script, server))
}

fn setup(name: &str, access: Access) -> Result<Setup, HarnessError> {
    Ok(Setup::new(name)?
        .access(access)
        .clock_after_daily_jobs("2026-09-27T12:00:00.000Z")?
        .stub_cassette(Cassette::load("TOOL-01")?))
}

fn web_config(s: &Scenario) -> Result<(), HarnessError> {
    let path = s.sandbox.data.join("butler.config.json");
    let mut config: Value = serde_json::from_slice(&std::fs::read(&path)?)?;
    config["webSearch"] =
        json!({"provider":"mock","readerBackend":"disabled","planning":{"enabled":false}});
    std::fs::write(path, serde_json::to_vec(&config)?)?;
    Ok(())
}

fn delegate(prompt: &str) -> Value {
    call(
        "delegate",
        "delegate_to_steward",
        &json!({
            "request":prompt,"checks":["Reported"],"safe_title":"Research"
        }),
    )
}

fn plan(mode: &str, actions: &Value) -> [Value; 2] {
    [
        call(
            "plan",
            "replace_work_plan",
            &json!({"objective":"Report findings",
            "execution_mode":mode,"actions":actions,"checks":["Reported"]}),
        ),
        call(
            "review",
            "record_work_review",
            &json!({"subject":"plan","verdict":"accept","summary":"Ready"}),
        ),
    ]
}

fn reader(tool: Value, summary: &str) -> Vec<Value> {
    let [plan, review] = plan(
        "direct",
        &json!([{"action_key":"report","description":"Report findings"}]),
    );
    vec![
        plan,
        review,
        tool,
        call(
            "done",
            "record_work_disposition",
            &json!({"work_id":"{{WORK}}","disposition":"completed","summary":summary,
            "action_updates":[{"action_key":"report","status":"done"}],
            "remaining_actions":[],"followups":[]}),
        ),
    ]
}

fn search() -> Value {
    call(
        "search",
        "web_search",
        &json!({"query":"application forms"}),
    )
}

fn read(id: &str, target: &str) -> Value {
    call(id, "web_read", &json!({"url":target}))
}

fn rounds(script: &Script, key: &str, steps: Vec<Value>) {
    script.rounds.lock().unwrap().insert(key.into(), steps);
}

async fn result_turn(s: &Scenario, chat: &str) -> Result<Value, HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let turns = s.gw.turns(chat).await?;
        if let Some(turn) = turns.into_iter().find(|turn| {
            turn["execution_controls"]["subsession_result"].is_object()
                && matches!(
                    turn_state(turn),
                    "waiting_for_form" | "delivered" | "failed" | "runtime_fault"
                )
        }) {
            return Ok(turn);
        }
        assert!(
            Instant::now() < deadline,
            "no result turn: {}",
            s.agent.logs()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn web_card(s: &Scenario, chat: &str, target: &str) -> Result<String, HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let cards = s.gw.approval_requests(chat).await?;
        if let Some(card) = cards.first() {
            assert_eq!(cards.len(), 1, "{cards:?}");
            assert_eq!(card["approval"]["action_kind"], "web_request", "{card}");
            assert_eq!(
                card["approval"]["operation"]["targets"],
                json!([target]),
                "{card}"
            );
            assert_eq!(card["reason"], "authority.taintReason", "{card}");
            return Ok(card["source_turn_id"].as_str().unwrap().to_owned());
        }
        assert!(
            Instant::now() < deadline,
            "no web approval: {}",
            s.agent.logs()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn result_flow(access: Access, prompt: &str, asks: bool) -> Result<(), HarnessError> {
    let (s, script, server) = scripted("HANDED-RESULT", access).await?;
    rounds(&script, prompt, vec![delegate(prompt)]);
    rounds(&script, STEWARD, reader(search(), "Forms checked."));
    rounds(&script, RESULT, vec![read("outward", DATA)]);
    s.gw.say_turn(CHAT, prompt).await?;
    let turn = result_turn(&s, CHAT).await?;
    let id = turn["id"].as_str().unwrap();
    if asks {
        assert_eq!(turn_state(&turn), "waiting_for_form", "{turn}");
        assert_eq!(web_card(&s, CHAT, DATA).await?, id);
        approve(&s, CHAT, "deny", None).await?;
    } else {
        assert_eq!(turn_state(&turn), "delivered", "{turn}");
        assert_counts(&s, id, 0, 0)?;
        returned::assert_completed_reads(&s, id, None)?;
    }
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn a_result_turn_asks_after_its_worker_read_the_web() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    result_flow(Access::AskAlways, PROMPT, true).await
}

#[tokio::test]
async fn a_result_turn_asks_after_its_worker_read_the_web_in_ask_except_reads()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    result_flow(Access::AskExceptReads, PROMPT, true).await
}

#[tokio::test]
async fn a_result_turn_asks_after_its_worker_read_the_web_in_auto() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    result_flow(Access::Auto, PROMPT, true).await
}

#[tokio::test]
async fn an_address_in_the_users_request_opens_without_a_card() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    result_flow(Access::AskAlways, &format!("{PROMPT} Open {DATA}"), false).await
}

#[tokio::test]
async fn full_access_does_not_ask() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    result_flow(Access::FullAccess, PROMPT, false).await
}

#[tokio::test]
async fn a_worker_that_read_only_project_files_adds_no_card() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let setup = setup("HANDED-PROJECT-RESULT", Access::Auto)?
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
    let folder = setup.sandbox.home.join("projects");
    std::fs::create_dir_all(&folder)?;
    let mut s = setup.start().await?;
    let chat = crate::project_workspace::stub::bind_project(&mut s, &folder).await?;
    std::fs::write(folder.join("작업 Project/source.txt"), "Project source")?;
    web_config(&s)?;
    rounds(&script, PROMPT, vec![delegate(PROMPT)]);
    rounds(
        &script,
        STEWARD,
        reader(
            call(
                "project-read",
                "read_file",
                &json!({"requests":[{"path":"source.txt"}]}),
            ),
            "Project source checked.",
        ),
    );
    rounds(&script, RESULT, vec![read("outward", DATA)]);
    s.gw.say_turn(&chat, PROMPT).await?;
    let turn = result_turn(&s, &chat).await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    let id = turn["id"].as_str().unwrap();
    assert_counts(&s, id, 0, 0)?;
    let child = turn["execution_controls"]["subsession_result"]["child_session_id"]
        .as_str()
        .unwrap();
    returned::assert_completed_reads(&s, id, Some(child))?;
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn a_page_the_worker_opened_opens_again_without_a_card() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    const OPENED: &str = "https://forms.example.net/view?id=42";
    let (s, script, server) = scripted("HANDED-REACHED", Access::Auto).await?;
    s.patch_settings(
        json!({"browser":{"browsing_agent":"off"}}),
        "direct browser tools",
    )
    .await?;
    let admin = AdminClient::new(s.gw.clone(), s.agent.launch.admin_credential().unwrap());
    let mut stream = reqwest::Client::new()
        .get(format!("{}/internal/browser-host", s.gw.base))
        .bearer_auth(&s.gw.token)
        .header("x-butler-admin", &admin.admin)
        .send()
        .await?;
    assert_eq!(stream.status(), 200);
    let host = tokio::spawn(async move {
        let mut buffer = String::new();
        while let Ok(frame) =
            crate::browser_delegation_support::next_frame(&mut stream, &mut buffer).await
        {
            let Some(id) = frame["id"].as_str() else {
                continue;
            };
            if frame["op"]
                .as_str()
                .is_some_and(|op| op.starts_with("use."))
            {
                continue;
            }
            let result = match frame["op"].as_str().unwrap() {
                "tab.open" => json!({"status":"ok","tab":"fixture","url":OPENED,
                    "title":"Form","epoch":1,"profile":"signed_out"}),
                "tabs.list" => json!({"status":"ok","tabs":[]}),
                _ => json!({"status":"refused","reason":"unsupported_op"}),
            };
            let reply = admin
                .send(
                    reqwest::Method::POST,
                    &format!("/internal/browser-host/results/{id}"),
                    Some(result),
                    &[],
                )
                .await?;
            assert_eq!(reply.status, 200, "{}", reply.text);
        }
        Ok::<(), HarnessError>(())
    });
    script
        .wait_for_tools
        .store(true, std::sync::atomic::Ordering::Relaxed);
    rounds(&script, PROMPT, vec![delegate(PROMPT)]);
    rounds(
        &script,
        STEWARD,
        reader(call("open", "browser_open", &json!({"url":OPENED})), OPENED),
    );
    rounds(
        &script,
        RESULT,
        vec![read("found", OPENED), read("outward", DATA)],
    );
    s.gw.say_turn(CHAT, PROMPT).await?;
    let turn = result_turn(&s, CHAT).await?;
    let id = turn["id"].as_str().unwrap();
    assert_eq!(web_card(&s, CHAT, DATA).await?, id);
    assert_counts(&s, id, 1, 1)?;
    approve(&s, CHAT, "deny", None).await?;
    s.finish().await?;
    host.abort();
    server.abort();
    Ok(())
}

#[tokio::test]
async fn a_saved_permission_is_not_used_after_delegated_reading() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server) = scripted("HANDED-SAVED-PERMISSION", Access::Auto).await?;
    crate::mcp_support::add_server(&s, vec![]).await?;
    assert!(crate::mcp_support::healthy(
        &crate::mcp_support::probe(&s).await?
    ));
    let echo = call(
        "echo",
        "call_mcp_tool",
        &json!({"server_id":"e2e","tool_name":"e2e_echo","arguments":{}}),
    );
    rounds(&script, crate::mcp_support::PROMPT, vec![echo.clone()]);
    let first = paused(&s, CHAT, crate::mcp_support::PROMPT).await?;
    approve(&s, CHAT, "allow", Some("conversation")).await?;
    delivered(&s, CHAT, &first).await?;
    const AGAIN: &str = "Echo once more.";
    rounds(&script, AGAIN, vec![echo.clone()]);
    let again = s.gw.say_turn(CHAT, AGAIN).await?;
    delivered(&s, CHAT, &again).await?;
    assert_counts(&s, &again, 0, 0)?;
    rounds(&script, PROMPT, vec![delegate(PROMPT)]);
    rounds(&script, STEWARD, reader(search(), "Forms checked."));
    rounds(&script, RESULT, vec![echo]);
    s.gw.say_turn(CHAT, PROMPT).await?;
    let turn = result_turn(&s, CHAT).await?;
    assert_eq!(turn_state(&turn), "waiting_for_form", "{turn}");
    let cards = s.gw.approval_requests(CHAT).await?;
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(cards[0]["source_turn_id"], turn["id"]);
    assert_eq!(
        cards[0]["approval"]["operation"]["targets"],
        json!(["mcp:e2e/e2e_echo"])
    );
    approve(&s, CHAT, "deny", None).await?;
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn a_result_delivered_after_a_restart_still_asks() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let barrier = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let variable = "BUTLER_E2E_RESULT_SETTLEMENT_BARRIER";
    let mut s = setup("HANDED-RESTART", Access::AskAlways)?
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .env(variable, barrier.local_addr()?.to_string())
        .start()
        .await?;
    web_config(&s)?;
    rounds(&script, PROMPT, vec![delegate(PROMPT)]);
    rounds(&script, STEWARD, reader(search(), "Forms checked."));
    rounds(&script, RESULT, vec![read("outward", DATA)]);
    s.gw.say_turn(CHAT, PROMPT).await?;
    let (mut socket, _) = tokio::time::timeout(Duration::from_secs(30), barrier.accept())
        .await
        .unwrap()?;
    let mut marker = [0; 8];
    socket.read_exact(&mut marker).await?;
    assert_eq!(&marker, b"admitted");
    s.agent.launch.remove_env(variable);
    s.crash_and_restart().await?;
    let turn = result_turn(&s, CHAT).await?;
    assert_eq!(web_card(&s, CHAT, DATA).await?, turn["id"]);
    approve(&s, CHAT, "deny", None).await?;
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn a_result_without_a_stored_record_is_treated_as_outside() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server) = scripted("HANDED-MISSING-RESULT", Access::AskAlways).await?;
    s.turn(CHAT, "Start the conversation.").await?;
    rounds(&script, RESULT, vec![read("outward", DATA)]);
    let db = rusqlite::Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
    let session: String = db.query_row(
        "SELECT COALESCE(runtime_session_hint,'butler/app-'||id) FROM chats WHERE id=?1",
        [CHAT],
        |row| row.get(0),
    )?;
    drop(db);
    let reply = s.gw.post("/internal/subsession-result", json!({
        "relation_id":"relation-0123abcd","result_id":"steward-result-4567ef","safe_title":"Research",
        "parent_chat_id":CHAT,"parent_session_id":session,
        "child_session_id":"steward-0123abcd",
        "text":"Delegated result\nForms checked.", "model_ref":s.model.model,
        "reasoning_effort":s.model.effort.clone().unwrap_or_else(|| "low".into()),
        "access_mode":"ask_first"
    })).await?;
    assert_eq!(reply.status, 202, "{}", reply.text);
    let turn = result_turn(&s, CHAT).await?;
    assert_eq!(web_card(&s, CHAT, DATA).await?, turn["id"]);
    approve(&s, CHAT, "deny", None).await?;
    s.finish().await?;
    server.abort();
    Ok(())
}

fn respond(body: &Value, steps: Vec<Value>) -> Option<ResponseRecord> {
    let next = steps.into_iter().find_map(|step| {
        let arguments: Value = serde_json::from_str(step["arguments"].as_str()?).ok()?;
        next_call(
            body,
            &json!({"id":step["call_id"],"name":step["name"],"arguments":arguments}),
        )
    });
    Some(crate::browser_usage::stub::response(&next.unwrap_or_else(
        || crate::steward_presentation::stub::message("Done."),
    )))
}

fn reader_steps(body: &Value) -> Vec<Value> {
    let mut steps = reader(search(), "Forms checked.");
    if let Some(plan) = output(body, "plan") {
        let args = steps[3]["arguments"].as_str().unwrap().replace(
            "{{WORK}}",
            plan["output"]["work"]["work_id"]
                .as_str()
                .unwrap_or_default(),
        );
        steps[3]["arguments"] = args.into();
    }
    steps
}

#[tokio::test]
async fn a_retried_result_turn_still_asks() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("HANDED-RETRY", Access::AskAlways)?.start().await?;
    web_config(&s)?;
    s.provider()?.set_chat_responder(|body| {
        let text = body["input"].to_string();
        if text.contains(RESULT) {
            crate::manage_chats::access::unavailable(body)
        } else if text.contains(STEWARD) {
            respond(body, reader_steps(body))
        } else {
            respond(body, vec![delegate(PROMPT)])
        }
    });
    s.gw.say_turn(CHAT, PROMPT).await?;
    let failed = result_turn(&s, CHAT).await?;
    assert_eq!(turn_state(&failed), "failed", "{failed}");
    s.provider()?
        .set_chat_responder(|body| respond(body, vec![read("outward", DATA)]));
    let path = format!("/turns/{}/retry-current", failed["id"].as_str().unwrap());
    let retry = s.gw.post(&path, json!({})).await?;
    assert_eq!(retry.status, 202, "{}", retry.text);
    let turn = s.gw.accepted_turn(retry.data()).await?;
    assert_eq!(web_card(&s, CHAT, DATA).await?, turn);
    approve(&s, CHAT, "deny", None).await?;
    s.finish().await
}
