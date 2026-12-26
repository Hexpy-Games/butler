//! Approvals parked by a version that let claude run its built-in tools.

use butler_e2e::e2e::{
    HarnessError,
    scenario::{Access, Scenario, Setup},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{claude_model, logged, reply, start_claude};
use crate::access_tiers::{approve, assert_counts, delivered, paused};

const COMMAND: &str = "echo ran > legacy-marker.txt";

fn run_command() -> Value {
    json!({ "call": { "name": "run_command", "arguments": {
        "command": COMMAND, "summary": "Run step", "state_effect": "mutation"
    } } })
}

/// What the old version wrote to an approved call's row before relaunching
/// claude.
const OLD_APPROVED_RESULT: &str = r#"{"message":"Approved; run by the external agent","ok":true}"#;

/// Pauses a turn on a `run_command` card, then stores the parked call as the
/// old version stored claude's `Bash`; `closed` also stores its row as that
/// version left it once approved. Returns the turn and its journal call.
async fn parked_bash(s: &mut Scenario, closed: bool) -> Result<(String, String), HarnessError> {
    let turn = paused(s, "general", "Run the command").await?;
    s.agent.terminate().await?;
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let stored: String = db.query_row(
        "SELECT authority_continuation_json FROM btcc_turns WHERE turn_id=?1",
        [&turn],
        |row| row.get(0),
    )?;
    let mut continuation: Value = serde_json::from_str(&stored)?;
    let arguments = json!({ "command": COMMAND });
    let call = &mut continuation["batch"]["calls"][0];
    call["origin"] = "external".into();
    call["name"] = "Bash".into();
    call["rawArguments"] = arguments.to_string().into();
    call["arguments"] = arguments;
    let rows = db.execute(
        "UPDATE btcc_turns SET authority_continuation_json=?1 WHERE turn_id=?2",
        rusqlite::params![continuation.to_string(), turn],
    )?;
    assert_eq!(rows, 1);
    let call_id = continuation["callId"].as_str().expect("call id").to_owned();
    if closed {
        let digest = format!("{:x}", Sha256::digest(OLD_APPROVED_RESULT.as_bytes()));
        let rows = db.execute(
            "UPDATE btcc_guided_tool_calls SET status='completed', result_json=?1, \
             result_sha256=?2 WHERE call_id=?3",
            rusqlite::params![OLD_APPROVED_RESULT, digest, call_id],
        )?;
        assert_eq!(rows, 1);
    }
    s.gw = s.agent.start_again().await?;
    Ok((turn, call_id))
}

fn row_status(s: &Scenario, call_id: &str) -> Result<String, HarnessError> {
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    Ok(db.query_row(
        "SELECT status FROM btcc_guided_tool_calls WHERE call_id=?1",
        [call_id],
        |row| row.get(0),
    )?)
}

fn setup(name: &str) -> Result<Setup, HarnessError> {
    Ok(Setup::new(name)?
        .access(Access::AskAlways)
        .without_credential()
        .model(claude_model()))
}

/// The prompt claude got on its second launch.
fn resumed_prompt(log_path: &std::path::Path) -> Result<String, HarnessError> {
    let blocks: Vec<String> = serde_json::from_str(&logged(log_path, "prompt_blocks")?[1])?;
    assert_eq!(blocks.len(), 1, "{blocks:?}");
    Ok(blocks[0].clone())
}

/// CLA-08: approving an old card does not run the call; claude is told to redo
/// it with Butler's tool, which asks once more.
#[tokio::test]
async fn cla_08_approved_old_call_is_redone_with_a_new_card() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let script = json!([
        [run_command(), { "say": "should-not-deliver" }],
        [run_command(), { "say": "should-not-deliver" }],
        [{ "say": "ran" }]
    ]);
    let (mut s, log_path) = start_claude(setup("CLA-08")?, script).await?;
    let marker = s.sandbox.chat_folder("general")?.join("legacy-marker.txt");
    let (turn, call_id) = parked_bash(&mut s, false).await?;

    approve(&s, "general", "allow", None).await?;
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while db.query_row(
        "SELECT count(*) FROM btcc_authority_requests WHERE source_turn_id=?1",
        [&turn],
        |row| row.get::<_, u64>(0),
    )? < 2
    {
        assert!(std::time::Instant::now() < deadline, "no second card");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    s.gw.wait_turn(
        "general",
        &turn,
        &["waiting_for_form"],
        std::time::Duration::from_secs(20),
    )
    .await?;
    assert_counts(&s, &turn, 2, 1)?;
    assert!(!marker.exists());
    assert_eq!(row_status(&s, &call_id)?, "cancelled");
    let prompt = resumed_prompt(&log_path)?;
    assert!(
        prompt.starts_with(&format!(
            "The user approved `Bash` with input {{\"command\":\"{COMMAND}\"}}."
        )),
        "{prompt}"
    );
    assert!(prompt.contains("no longer available"), "{prompt}");

    approve(&s, "general", "allow", None).await?;
    delivered(&s, "general", &turn).await?;
    assert_eq!(reply(&s, &turn).await?, "ran");
    assert!(marker.exists());
    assert_counts(&s, &turn, 2, 0)?;
    s.finish().await
}

/// CLA-09: denying an old card closes its row and runs nothing.
#[tokio::test]
async fn cla_09_denied_old_call_is_cancelled() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let script = json!([
        [run_command(), { "say": "should-not-deliver" }],
        [{ "say": "skipped" }]
    ]);
    let (mut s, log_path) = start_claude(setup("CLA-09")?, script).await?;
    let marker = s.sandbox.chat_folder("general")?.join("legacy-marker.txt");
    let (turn, call_id) = parked_bash(&mut s, false).await?;

    approve(&s, "general", "deny", None).await?;
    delivered(&s, "general", &turn).await?;
    assert_eq!(reply(&s, &turn).await?, "skipped");
    assert_eq!(
        resumed_prompt(&log_path)?,
        "The user denied `Bash`. Do not retry it; continue without it or explain."
    );
    assert_eq!(row_status(&s, &call_id)?, "cancelled");
    assert!(!marker.exists());
    assert_counts(&s, &turn, 1, 0)?;
    s.finish().await
}

/// CLA-12: feedback on an old card closes its row and reaches claude.
#[tokio::test]
async fn cla_12_modified_old_call_passes_the_feedback_on() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let script = json!([
        [run_command(), { "say": "should-not-deliver" }],
        [{ "say": "changed" }]
    ]);
    let (mut s, log_path) = start_claude(setup("CLA-12")?, script).await?;
    let marker = s.sandbox.chat_folder("general")?.join("legacy-marker.txt");
    let (turn, call_id) = parked_bash(&mut s, false).await?;

    let cards = s.gw.approval_requests("general").await?;
    let reference = cards[0]["request_ref"].as_str().expect("request ref");
    let reply_to_card =
        s.gw.post(
            &format!("/authority-requests/{reference}/modify?session_id=general"),
            json!({"instruction": "write to another file"}),
        )
        .await?;
    assert_eq!(reply_to_card.status, 202, "{}", reply_to_card.text);
    delivered(&s, "general", &turn).await?;
    assert_eq!(reply(&s, &turn).await?, "changed");
    assert_eq!(
        resumed_prompt(&log_path)?,
        "The user did not approve `Bash` and said: write to another file. Continue accordingly."
    );
    assert_eq!(row_status(&s, &call_id)?, "cancelled");
    assert!(!marker.exists());
    s.finish().await
}

/// CLA-13: an old approval whose row was already closed, by a restart after the
/// old version closed it, still resumes and says the call may have run.
#[tokio::test]
async fn cla_13_approval_after_the_old_row_closed() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let script = json!([
        [run_command(), { "say": "should-not-deliver" }],
        [{ "say": "checked" }]
    ]);
    let (mut s, log_path) = start_claude(setup("CLA-13")?, script).await?;
    let (turn, call_id) = parked_bash(&mut s, true).await?;

    approve(&s, "general", "allow", None).await?;
    delivered(&s, "general", &turn).await?;
    assert_eq!(reply(&s, &turn).await?, "checked");
    assert_eq!(
        resumed_prompt(&log_path)?,
        format!(
            "The user approved `Bash` with input {{\"command\":\"{COMMAND}\"}}. It may already have run before a restart. Check first, and if it still needs doing, do it with the matching Butler tool; the user will be asked to approve it again."
        )
    );
    assert_eq!(row_status(&s, &call_id)?, "completed");
    s.finish().await
}
