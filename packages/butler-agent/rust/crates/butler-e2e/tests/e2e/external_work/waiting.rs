//! EXW-01 to EXW-05, EXW-10, EXW-13 and EXW-14: a turn of an external program waits for the child work it
//! started, and gets its outcome.

use butler_e2e::e2e::{HarnessError, events::LiveEvents, gateway::turn_state, scenario::Access};
use serde_json::{Value, json};

use super::support::{Cli, External, setup, start};

pub(crate) fn call(name: &str, arguments: &Value) -> Value {
    json!({ "call": { "name": name, "arguments": arguments } })
}

pub(crate) fn say(text: &str) -> Value {
    json!({ "say": text })
}

pub(crate) fn delegate(request: &str) -> Value {
    call(
        "delegate_to_steward",
        &json!({"request":request,"checks":["Evidence verified"],"safe_title":request}),
    )
}

pub(crate) fn delegate_worker() -> Value {
    call(
        "delegate_to_worker",
        &json!({"action_key":"check-0","objective":"Verify 0",
            "acceptance_criteria":["Evidence verified"],"implementation_brief":"Verify 0",
            "task":{"scope":{"owns":[{"subject":"batch","aspects":["check-0"]}],
                "paths":["tasks/check-0"]},"output":{"format":"text","fields":["summary"]}}}),
    )
}

pub(crate) fn plan(mode: &str) -> Value {
    call(
        "replace_work_plan",
        &json!({"subjects":[{"key":"batch","label":"Batch"}],"objective":"Verify the batch",
            "execution_mode":mode,
            "actions":[{"action_key":"check-0","description":"Verify evidence","dependency_keys":[]}],
            "checks":["Evidence verified"]}),
    )
}

pub(crate) fn review() -> Value {
    call(
        "record_work_review",
        &json!({"subject":"plan","verdict":"accept","summary":"Ready"}),
    )
}

pub(crate) fn completed() -> Value {
    call(
        "record_work_disposition",
        &json!({"work_id":"$WORK_ID","disposition":"completed","summary":"Evidence verified",
            "action_updates":[{"action_key":"check-0","status":"done"}],
            "remaining_actions":[],"followups":[]}),
    )
}

/// The steps of a chat that records settled Work of its own.
pub(crate) fn settled_work() -> [Value; 3] {
    [plan("direct"), review(), completed()]
}

/// A child that, once released, settles its Work and reports.
fn settling_child(release: &std::path::Path, report: &str) -> Value {
    json!([plan("direct"), review(), { "wait_for": release }, completed(), say(report)])
}

/// The only child result is `status`.
fn child_result(status: &str) -> String {
    format!("SELECT count(*)=1 AND min(status)='{status}' FROM btcc_steward_results")
}

async fn chat_waits_and_answers_once(cli: Cli) -> Result<(), HarnessError> {
    chat_waits_after_delegating(cli, "EXW-01", say("interim-words")).await
}

/// The chat waits, shows nothing of what the program said meanwhile, and
/// answers once in the session it left.
pub(crate) async fn chat_waits_after_delegating(
    cli: Cli,
    name: &str,
    next_reply: Value,
) -> Result<(), HarnessError> {
    let setup = setup(cli, name, Access::FullAccess)?;
    let release = setup.sandbox.home.join("release");
    let script = json!([
        [delegate("Verify the batch"), next_reply],
        settling_child(&release, "child says: verified"),
        [say("final answer")]
    ]);
    let run = start(cli, setup, script).await?;
    let live = LiveEvents::subscribe(&run.s.gw, 0).await?;
    run.s.gw.say_turn("general", "Verify the batch").await?;
    run.chat_waits().await?;
    assert_eq!(run.answers().await?, Vec::<String>::new());
    assert!(run.holds(
        "SELECT final_payload_json IS NULL FROM btcc_turns \
         WHERE session_id='butler/app-general'"
    )?);
    std::fs::write(&release, "")?;
    run.answered("final answer").await?;
    assert_eq!(run.answers().await?, ["final answer"]);
    assert!(run.holds(&child_result("success"))?);
    assert!(run.resumed_first_session());
    let seen = json!(live.snapshot()).to_string();
    assert!(!seen.contains("interim-words"), "{seen}");
    run.s.finish().await
}

/// EXW-02: a Steward run by the program waits for its Worker, which finishes,
/// also when the program goes straight on to another call.
async fn steward_waits_for_its_worker(cli: Cli) -> Result<(), HarnessError> {
    let setup = setup(cli, "EXW-02", Access::FullAccess)?;
    let release = setup.sandbox.home.join("release");
    let script = json!([
        [delegate("Verify the batch"), say("chat interim")],
        [plan("workers"), review(), delegate_worker(), call("wait_for_worker", &json!({})),
            call("list_todo_list", &json!({})), say("steward interim")],
        [plan("direct"), review(), { "wait_for": release }, completed(), say("worker says: verified")],
        [completed(), say("steward says: verified")],
        [say("all verified")]
    ]);
    let run = start(cli, setup, script).await?;
    run.s.gw.say_turn("general", "Verify the batch").await?;
    run.until(
        "SELECT EXISTS(SELECT 1 FROM btcc_turns WHERE session_id LIKE '%steward%' \
         AND suspension_reason='waiting_for_worker')",
    )
    .await?;
    run.chat_waits().await?;
    assert!(run.holds("SELECT count(*)=0 FROM btcc_steward_results")?);
    std::fs::write(&release, "")?;
    run.answered("all verified").await?;
    assert_eq!(run.answers().await?, ["all verified"]);
    assert!(run.holds(
        "SELECT count(*)=2 AND min(status)='success' AND max(status)='success' \
         FROM btcc_steward_results"
    )?);
    run.s.finish().await
}

/// EXW-03: the chat that waits gets its child's failure and answers it.
async fn child_failure_reaches_the_waiting_chat(cli: Cli) -> Result<(), HarnessError> {
    let setup = setup(cli, "EXW-03", Access::FullAccess)?;
    let release = setup.sandbox.home.join("release");
    let breaks = match cli {
        Cli::Claude => json!({ "fail": "child broke" }),
        Cli::Agy => json!({ "tool_update": "mcp_other_x" }),
    };
    let script = json!([
        [delegate("Verify the batch"), say("chat interim")],
        [{ "wait_for": release }, breaks],
        [say("it failed")]
    ]);
    let run = start(cli, setup, script).await?;
    run.s.gw.say_turn("general", "Verify the batch").await?;
    run.chat_waits().await?;
    std::fs::write(&release, "")?;
    run.answered("it failed").await?;
    assert_eq!(run.answers().await?, ["it failed"]);
    assert!(run.holds(&child_result("failed"))?);
    run.s.finish().await
}

/// EXW-04: the user stops the child card while the chat waits.
async fn stopped_child_settles_the_waiting_chat(cli: Cli) -> Result<(), HarnessError> {
    let setup = setup(cli, "EXW-04", Access::FullAccess)?;
    let never = setup.sandbox.home.join("never");
    let script = json!([
        [delegate("Verify the batch"), say("chat interim")],
        [{ "wait_for": never }],
        [say("stopped")]
    ]);
    let run = start(cli, setup, script).await?;
    run.s.gw.say_turn("general", "Verify the batch").await?;
    run.chat_waits().await?;
    run.started(2).await;
    stop_child(&run).await?;
    run.until(&child_result("cancelled")).await?;
    run.answered("stopped").await?;
    run.until("SELECT EXISTS(SELECT 1 FROM btcc_subsession_outbox WHERE status='delivered')")
        .await?;
    for turn in run.s.gw.turns("general").await? {
        assert_eq!(turn_state(&turn), "delivered", "{turn}");
    }
    assert!(
        !json!(run.s.gw.messages("general").await?)
            .to_string()
            .contains("chat interim")
    );
    run.s.finish().await
}

async fn stop_child(run: &External) -> Result<(), HarnessError> {
    let db = rusqlite::Connection::open(run.s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let relation: String = db.query_row(
        "SELECT relation_id FROM btcc_session_relations",
        [],
        |row| row.get(0),
    )?;
    let reply = run
        .s
        .gw
        .post(
            &format!("/steward-relations/{relation}/cancel"),
            json!({"parent_session_id":"general"}),
        )
        .await?;
    assert_eq!(reply.status, 202, "{reply:?}");
    Ok(())
}

/// EXW-05: both delegations of one reply run before the chat waits.
#[tokio::test]
async fn exw_05_claude_one_reply_delegates_twice() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup(Cli::Claude, "EXW-05", Access::FullAccess)?;
    let release = setup.sandbox.home.join("release");
    let child = settling_child(&release, "child done");
    let reply = [delegate("Verify the first"), delegate("Verify the second")];
    let script = json!([
        [{ "reply": [reply[0]["call"], reply[1]["call"]] }, say("chat interim")],
        child,
        child,
        [say("answer")],
        [say("answer")]
    ]);
    let run = start(Cli::Claude, setup, script).await?;
    run.s.gw.say_turn("general", "Verify both").await?;
    run.chat_waits().await?;
    assert!(run.holds("SELECT count(*)=2 FROM btcc_session_relations")?);
    assert_eq!(run.answers().await?, Vec::<String>::new());
    std::fs::write(&release, "")?;
    run.until(
        "SELECT count(*)=2 AND min(status)='success' AND max(status)='success' \
         FROM btcc_steward_results",
    )
    .await?;
    run.until(
        "SELECT count(*)=2 AND min(status)='delivered' AND max(status)='delivered' \
         FROM btcc_subsession_outbox",
    )
    .await?;
    // Each result is answered, and the turn that waited is settled.
    run.until(
        "SELECT count(*)=3 AND min(semantic_state)='delivered' AND max(semantic_state)='delivered' \
         FROM btcc_turns WHERE session_id='butler/app-general'",
    )
    .await?;
    run.answered("answer").await?;
    let answers = run.answers().await?;
    assert!(answers.iter().all(|text| text == "answer"), "{answers:?}");
    run.s.finish().await
}

/// EXW-10: a program that fails after it started child work still leaves the
/// chat waiting for it.
async fn failure_after_delegating_still_waits(cli: Cli) -> Result<(), HarnessError> {
    let setup = setup(cli, "EXW-10", Access::FullAccess)?;
    let release = setup.sandbox.home.join("release");
    let script = json!([
        [delegate("Verify the batch"), { "fail": "program broke" }],
        settling_child(&release, "child says: verified"),
        [say("final answer")]
    ]);
    let run = start(cli, setup, script).await?;
    run.s.gw.say_turn("general", "Verify the batch").await?;
    run.chat_waits().await?;
    std::fs::write(&release, "")?;
    run.answered("final answer").await?;
    assert_eq!(run.answers().await?, ["final answer"]);
    run.s.finish().await
}

/// EXW-13: a call of the next reply that would need approval does not run and
/// asks for no card: the chat already waits.
async fn no_card_after_the_wait(cli: Cli) -> Result<(), HarnessError> {
    let setup = setup(cli, "EXW-13", Access::AskAlways)?;
    let folder = setup.sandbox.chat_folder("general")?;
    let release = setup.sandbox.home.join("release");
    let write = call("write_file", &json!({"path":"out.txt","content":"x"}));
    let script = json!([
        [delegate("Verify the batch"), write, say("chat interim")],
        settling_child(&release, "child says: verified"),
        [say("final answer")]
    ]);
    let run = start(cli, setup, script).await?;
    run.s.gw.say_turn("general", "Verify the batch").await?;
    run.chat_waits().await?;
    let cards = run.s.gw.approval_requests("general").await?;
    assert_eq!(cards, Vec::<Value>::new());
    std::fs::write(&release, "")?;
    run.answered("final answer").await?;
    assert_eq!(run.answers().await?, ["final answer"]);
    assert!(!folder.join("out.txt").exists());
    run.s.finish().await
}

/// EXW-14: the last call of a reply decides: closing the Work right after the
/// delegation starts the final report instead of a wait.
async fn closing_after_the_delegation_reports(cli: Cli) -> Result<(), HarnessError> {
    let setup = setup(cli, "EXW-14", Access::FullAccess)?;
    let release = setup.sandbox.home.join("release");
    // The delegation took over the Work, so only its child can complete it.
    let close = call(
        "record_work_disposition",
        &json!({"work_id":"$WORK_ID","disposition":"blocked","summary":"Handed over",
            "next_condition":"The child reports"}),
    );
    let delegation = delegate("Verify the batch");
    let write = call("write_file", &json!({"path":"out.txt","content":"x"}));
    let script = json!([
        [plan("direct"), review(), { "reply": [delegation["call"], close["call"]] }, write, say("report")],
        settling_child(&release, "child says: verified"),
        [say("final answer")]
    ]);
    let run = start(cli, setup, script).await?;
    run.s.gw.say_turn("general", "Verify the batch").await?;
    run.answered("report").await?;
    let results = run.tool_results();
    // The child's results are in the same log.
    for expected in [
        "Execution is settled.",
        "final_report_tool_execution_blocked",
    ] {
        let seen = results.iter().any(|result| result.contains(expected));
        assert!(seen, "{expected}: {results:?}");
    }
    std::fs::write(&release, "")?;
    run.answered("final answer").await?;
    assert_eq!(run.answers().await?, ["report", "final answer"]);
    assert!(run.holds(&child_result("success"))?);
    run.s.finish().await
}

both! {
    no_card_after_the_wait: exw_13_claude_no_card_after_the_wait, exw_13_agy_no_card_after_the_wait;
    closing_after_the_delegation_reports: exw_14_claude_closes_after_delegating, exw_14_agy_closes_after_delegating;
    failure_after_delegating_still_waits: exw_10_claude_fails_after_delegating, exw_10_agy_fails_after_delegating;
    chat_waits_and_answers_once: exw_01_claude_chat_waits, exw_01_agy_chat_waits;
    steward_waits_for_its_worker: exw_02_claude_steward_waits, exw_02_agy_steward_waits;
    child_failure_reaches_the_waiting_chat: exw_03_claude_child_fails, exw_03_agy_child_fails;
    stopped_child_settles_the_waiting_chat: exw_04_claude_child_stopped, exw_04_agy_child_stopped;
}
