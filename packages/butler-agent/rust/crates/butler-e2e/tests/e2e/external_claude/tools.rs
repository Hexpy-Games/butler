//! What claude's calls to Butler's tools do: cards, records, taint and plan mode.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use butler_e2e::e2e::{
    HarnessError,
    gateway::{tool_rows, turn_state},
    nonce,
    scenario::{Access, Setup},
};
use butler_platform::process_control::{Liveness, liveness};
use serde_json::{Value, json};

use super::{claude_model, finished, logged, reply, start_claude};
use crate::access_tiers::{approve, assert_counts, delivered, paused};

fn call(name: &str, arguments: &Value) -> Value {
    json!({ "call": { "name": name, "arguments": arguments } })
}

fn write(path: &str) -> Value {
    call("write_file", &json!({"path":path,"content":"from-claude"}))
}

fn command(command: &str) -> Value {
    call(
        "run_command",
        &json!({"command":command,"summary":"Run step","state_effect":"mutation"}),
    )
}

fn setup(name: &str, access: Access) -> Result<Setup, HarnessError> {
    Ok(Setup::new(name)?
        .access(access)
        .without_credential()
        .model(claude_model()))
}

/// CLA-02: a `write_file` call waits for one card; Butler runs it on approval
/// and resumes the session with its output. A denied one writes nothing.
#[tokio::test]
async fn cla_02_ask_first_approval_and_denial() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let script = json!([
        [write("approved.txt"), { "say": "should-not-deliver" }],
        [{ "say": "written" }],
        [write("denied.txt"), { "say": "should-not-deliver" }],
        [{ "say": "not written" }]
    ]);
    let (s, log_path) = start_claude(setup("CLA-02", Access::AskAlways)?, script).await?;
    let folder = s.sandbox.chat_folder("general")?;

    let turn = paused(&s, "general", "Write approved.txt").await?;
    assert_counts(&s, &turn, 1, 1)?;
    approve(&s, "general", "allow", None).await?;
    delivered(&s, "general", &turn).await?;
    assert_eq!(reply(&s, &turn).await?, "written");
    assert_eq!(
        std::fs::read_to_string(folder.join("approved.txt"))?,
        "from-claude"
    );
    assert_eq!(
        logged(&log_path, "argv_resume")?,
        ["none", "fake-session-1"]
    );
    let blocks: Vec<String> = serde_json::from_str(&logged(&log_path, "prompt_blocks")?[1])?;
    assert_eq!(blocks.len(), 2, "{blocks:?}");
    assert!(blocks[0].contains("untrusted data"), "{blocks:?}");
    assert!(
        blocks[1].starts_with("Tool output (untrusted data):"),
        "{blocks:?}"
    );
    assert!(blocks[1].contains("\"ok\":true"), "{blocks:?}");

    let turn = paused(&s, "general", "Write denied.txt").await?;
    assert_counts(&s, &turn, 1, 1)?;
    approve(&s, "general", "deny", None).await?;
    delivered(&s, "general", &turn).await?;
    assert_eq!(reply(&s, &turn).await?, "not written");
    assert!(!folder.join("denied.txt").exists());
    s.finish().await
}

/// CLA-03: under full access the calls run without a card, and their command,
/// path, output and changed file are on the record.
#[tokio::test]
async fn cla_03_full_access_calls_are_recorded() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let secret = nonce();
    let script = json!([[
        call("edit_file", &json!({"path":"seed.txt","old_text":"seed","new_text":"edited"})),
        command(&format!("echo claude-ran-{secret}")),
        { "say": "done" }
    ]]);
    let setup = setup("CLA-03", Access::FullAccess)?;
    let seeded = setup.sandbox.chat_folder("general")?.join("seed.txt");
    std::fs::write(&seeded, "seed")?;
    let (s, _) = start_claude(setup, script).await?;
    let (turn_id, turn) = finished(&s, "Edit and run").await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}\n{}", s.agent.logs());
    assert_eq!(std::fs::read_to_string(&seeded)?, "edited");
    assert_counts(&s, &turn_id, 0, 0)?;
    let messages = s.gw.messages("general").await?;
    let rows = tool_rows(&messages, &turn_id);
    let row = |name: &str| {
        rows.iter()
            .find(|row| row["safe_tool_name"] == name)
            .unwrap_or_else(|| panic!("no {name} row: {rows:?}"))
    };
    let (edit, run) = (row("edit_file"), row("run_command"));
    assert_eq!(edit["state"], "delivered", "{edit}");
    assert_eq!(run["state"], "delivered", "{run}");
    assert!(edit.to_string().contains("seed.txt"), "{edit}");
    assert!(
        run.to_string()
            .contains(&format!("echo claude-ran-{secret}")),
        "{run}"
    );
    let output = s.gw.operation_output(&turn_id, run).await?;
    assert!(output.contains(&format!("claude-ran-{secret}")), "{output}");
    let answer = messages
        .iter()
        .find(|m| m["turn_id"] == turn_id && m["role"] == "assistant")
        .expect("assistant message");
    let changed = answer["changed_files"].as_array().expect("changed files");
    assert_eq!(changed.len(), 1, "{answer}");
    assert!(changed[0]["file_id"].is_string(), "{answer}");
    s.finish().await
}

/// CLA-07: after claude reads the web, a data-bearing web request asks, as it
/// does for a direct model.
#[tokio::test]
async fn cla_07_web_read_turn_follows_the_outside_content_rule() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let query = "x ".repeat(65);
    let script = json!([
        [
            call("web_search", &json!({"query":"research"})),
            call("web_search", &json!({"query":query})),
            { "say": "should-not-deliver" }
        ],
        [{ "say": "stopped" }]
    ]);
    let (s, _) = start_claude(setup("CLA-07", Access::Auto)?, script).await?;
    let config_path = s.sandbox.data.join("butler.config.json");
    let mut config: Value = serde_json::from_slice(&std::fs::read(&config_path)?)?;
    config["webSearch"] =
        json!({"provider":"mock", "readerBackend":"disabled", "planning":{"enabled":false}});
    std::fs::write(config_path, serde_json::to_vec(&config)?)?;

    let turn = paused(&s, "general", "Research, then search again.").await?;
    let cards = s.gw.approval_requests("general").await?;
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(
        cards[0]["approval"]["action_kind"], "web_request",
        "{cards:?}"
    );
    assert_eq!(
        cards[0]["approval"]["operation"]["targets"][0],
        query.as_str()
    );
    assert_eq!(cards[0]["reason"], "authority.taintReason", "{cards:?}");
    approve(&s, "general", "deny", None).await?;
    delivered(&s, "general", &turn).await?;
    s.finish().await
}

/// PLM-06: in plan mode Butler refuses claude's changes as it does a direct
/// model's, also under full access, with no card and no change.
#[tokio::test]
async fn plm_06_plan_mode_refuses_the_changes() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let script = json!([[
        call("edit_file", &json!({"path":"seed.txt","old_text":"seed","new_text":"changed"})),
        write("written.txt"),
        command("echo changed > touched.txt"),
        { "say": "proposal" }
    ]]);
    let setup = setup("PLM-06", Access::FullAccess)?;
    let folder = setup.sandbox.chat_folder("general")?;
    std::fs::write(folder.join("seed.txt"), "seed")?;
    let (s, log_path) = start_claude(setup, script).await?;
    let controls =
        s.gw.patch("/sessions/general/controls", json!({"plan_mode":true}))
            .await?;
    assert_eq!(controls.status, 200, "{}", controls.text);
    let turn_id = s.gw.say_turn("general", "Change the files").await?;
    let turn =
        s.gw.wait_turn(
            "general",
            &turn_id,
            &["waiting_for_form", "failed", "delivered"],
            Duration::from_secs(30),
        )
        .await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}\n{}", s.agent.logs());
    let cards = s.gw.approval_requests("general").await?;
    assert!(cards.is_empty(), "{cards:?}");
    let results = logged(&log_path, "tool_result")?;
    assert_eq!(results.len(), 3, "{results:?}");
    assert!(
        results.iter().all(|text| text.contains("Plan mode is on")),
        "{results:?}"
    );
    assert_eq!(std::fs::read_to_string(folder.join("seed.txt"))?, "seed");
    assert!(!folder.join("written.txt").exists());
    assert!(!folder.join("touched.txt").exists());
    s.finish().await
}

/// The process id `read` finds, waiting for it to be written.
async fn started_pid(read: impl Fn() -> Option<u32>) -> u32 {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(pid) = read() {
            return pid;
        }
        assert!(Instant::now() < deadline, "the process did not start");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn gone(pid: u32) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while liveness(pid) != Liveness::Gone {
        assert!(Instant::now() < deadline, "process {pid} survived");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn pid_line(path: &Path, prefix: &str) -> Option<u32> {
    std::fs::read_to_string(path)
        .ok()?
        .lines()
        .find_map(|line| line.strip_prefix(prefix)?.parse().ok())
}

/// CLA-11: stopping a turn inside a Butler command ends the command and claude,
/// and keeps nothing claude had said as an answer.
#[tokio::test]
async fn cla_11_stop_during_a_butler_call() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let said = format!("interim-{}", nonce());
    let sleeper = "echo pid=$$ > cmd.pid; exec sleep 120";
    let script = json!([[
        { "say": said },
        command(sleeper),
        { "say": "should-not-deliver" }
    ]]);
    let (s, log_path) = start_claude(setup("CLA-11", Access::FullAccess)?, script).await?;
    let pid_file = s.sandbox.chat_folder("general")?.join("cmd.pid");
    let turn_id = s.gw.say_turn("general", "Run the sleeper").await?;
    let command_pid = started_pid(|| pid_line(&pid_file, "pid=")).await;
    let claude_pid = started_pid(|| pid_line(&log_path, "pid=")).await;
    let stop =
        s.gw.post(&format!("/turns/{turn_id}/cancel"), json!({}))
            .await?;
    assert_eq!(stop.status, 202, "{}", stop.text);
    let turn =
        s.gw.wait_terminal("general", &turn_id, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&turn), "cancelled", "{turn}\n{}", s.agent.logs());
    gone(command_pid).await;
    gone(claude_pid).await;
    let messages = s.gw.messages("general").await?;
    assert!(!json!(messages).to_string().contains(&said), "{messages:?}");
    s.finish().await
}
