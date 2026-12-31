//! EXW-06 to EXW-09, EXW-11 and EXW-12: an external program's answer is checked before delivery.

use butler_e2e::e2e::{HarnessError, events::LiveEvents, gateway::turn_state, scenario::Access};
use butler_platform::command_sandbox;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

use super::support::{CHECK, Cli, configure, payloads, script_hook, setup, start};
use super::waiting::{call, say, settled_work};
use crate::access_tiers::{approve, delivered, paused};

/// EXW-06: an answer a Stop hook refuses once is replaced by the next one of
/// the same process.
async fn refused_answer_is_replaced(cli: Cli) -> Result<(), HarnessError> {
    let setup = setup(cli, "EXW-06", Access::FullAccess)?;
    let seen = setup.sandbox.home.join("payloads.jsonl");
    let hook = script_hook(
        &setup,
        "observe",
        &json!({"HOOK_OUTPUT":seen,"HOOK_STOP_ONCE":setup.sandbox.home.join("stop-once")}),
    )?;
    configure(&setup, &hook)?;
    let run = start(
        cli,
        setup,
        json!([[say("first-answer")], [say("second-answer")]]),
    )
    .await?;
    let live = LiveEvents::subscribe(&run.s.gw, 0).await?;
    run.s.gw.say_turn("general", "Answer me").await?;
    run.answered("second-answer").await?;
    assert_eq!(run.answers().await?, ["second-answer"]);
    assert_eq!(run.processes(), 1);
    let prompts = run.prompts();
    assert_eq!(prompts.len(), 2, "{prompts:?}");
    assert!(
        prompts[1].starts_with(&format!("{CHECK}\n\nobserve: Continue once")),
        "{prompts:?}"
    );
    let active: Vec<Value> = payloads(&seen)?
        .iter()
        .map(|payload| payload["stop_hook_active"].clone())
        .collect();
    assert_eq!(active, [false, true]);
    live.wait_for(Duration::from_secs(10), |event| {
        event["payload"]["event"]["payload"]["reason"] == "answer_rejected"
    })
    .await?;
    run.s.finish().await
}

/// EXW-07: a hook that always refuses gets three requests in all, across an
/// approval card, and then the answer is delivered.
async fn refusals_are_limited(cli: Cli) -> Result<(), HarnessError> {
    let setup = setup(cli, "EXW-07", Access::AskAlways)?;
    let refuse = if command_sandbox::POSIX_SHELL {
        "echo 'Not yet' >&2; exit 2"
    } else {
        "echo Not yet 1>&2 & exit /b 2"
    };
    configure(
        &setup,
        &json!({"id":"never","event":"Stop","type":"command","command":refuse,"timeout_ms":60000}),
    )?;
    let write = call("write_file", &json!({"path":"out.txt","content":"x"}));
    let script = json!([
        [say("answer-1")],
        [write, say("not delivered")],
        [say("answer-2")],
        [say("answer-3")],
        [say("answer-4")]
    ]);
    let run = start(cli, setup, script).await?;
    let turn = paused(&run.s, "general", "Answer me").await?;
    approve(&run.s, "general", "allow", None).await?;
    run.answered("answer-4").await?;
    let prompts = run.prompts();
    assert_eq!(prompts.len(), 5, "{prompts:?}");
    let checks = prompts.iter().filter(|p| p.starts_with(CHECK)).count();
    assert_eq!(checks, 3, "{prompts:?}");
    let ended = run.s.gw.turn("general", &turn).await?.unwrap();
    assert_eq!(turn_state(&ended), "delivered", "{ended}");
    let shown = run.answers().await?;
    assert_eq!(shown, ["answer-4"]);
    run.s.finish().await
}

/// EXW-08: once its Work is settled claude is told to report, its next command
/// is refused, and answer blocks still run.
#[tokio::test]
async fn exw_08_claude_final_report_closes_execution() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup(Cli::Claude, "EXW-08", Access::FullAccess)?;
    let folder = setup.sandbox.chat_folder("general")?;
    let command = call(
        "run_command",
        &json!({"command":"echo ran > ran.txt","summary":"Run step","state_effect":"mutation"}),
    );
    let blocks = call(
        "answer_blocks",
        &json!({"v":1,"blocks":[{"type":"cards","id":"methods","items":[
            {"title":"Method A","text":"First method."},{"title":"Method B","text":"Second method."}]}]}),
    );
    let [plan, review, disposition] = settled_work();
    let script = json!([[plan, review, disposition, command, blocks, say("report")]]);
    let run = start(Cli::Claude, setup, script).await?;
    run.s.gw.say_turn("general", "Record and report").await?;
    run.answered("report").await?;
    let results = run.tool_results();
    assert_eq!(results.len(), 5, "{results:?}");
    assert!(results[2].contains("Execution is settled."), "{results:?}");
    assert!(
        results[3].contains("final_report_tool_execution_blocked"),
        "{results:?}"
    );
    assert!(results[4].contains("\"ok\":true"), "{results:?}");
    assert!(!folder.join("ran.txt").exists());
    let messages = run.s.gw.messages("general").await?;
    let reply = messages.iter().find(|m| m["text"] == "report").unwrap();
    assert_eq!(
        reply["answer_blocks"].as_array().map(Vec::len),
        Some(1),
        "{reply}"
    );
    run.s.finish().await
}

/// EXW-09: a stop while the answer is being checked sends claude nothing more.
#[tokio::test]
async fn exw_09_claude_stop_during_the_check() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup(Cli::Claude, "EXW-09", Access::FullAccess)?;
    let held = setup.sandbox.home.join("held");
    let release = setup.sandbox.home.join("release");
    let hook = script_hook(
        &setup,
        "hold",
        &json!({"HOOK_HELD":held,"HOOK_RELEASE":release,
            "HOOK_TEXT":"{\"decision\":\"deny\",\"reason\":\"Go on\"}"}),
    )?;
    configure(&setup, &hook)?;
    let mut run = start(
        Cli::Claude,
        setup,
        json!([[say("held-answer")], [say("never")]]),
    )
    .await?;
    let turn = run.s.gw.say_turn("general", "Answer me").await?;
    let deadline = Instant::now() + Duration::from_secs(30);
    while !held.exists() {
        assert!(
            Instant::now() < deadline,
            "no check\n{}",
            run.s.agent.logs()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let stopped = run
        .s
        .gw
        .post(&format!("/turns/{turn}/cancel"), json!({}))
        .await?;
    assert_eq!(stopped.status, 202, "{}", stopped.text);
    let ended = run
        .s
        .gw
        .wait_terminal("general", &turn, Duration::from_secs(30))
        .await?;
    assert_eq!(turn_state(&ended), "cancelled", "{ended}");
    std::fs::write(&release, "")?;
    // A graceful restart waits out the cut run: what follows is what it sent.
    run.s.restart().await?;
    assert_eq!(run.prompts().len(), 1, "{:?}", run.prompts());
    run.s.finish().await
}

/// EXW-11: a denied call counts as a result: the answer to it is not sent back
/// as one that rests on records alone, only for the Work it left open.
async fn denied_call_is_no_record(cli: Cli) -> Result<(), HarnessError> {
    let work = call("start_work", &json!({"objective":"Write it"}));
    let write = call("write_file", &json!({"path":"out.txt","content":"x"}));
    let script = json!([
        [work, write, say("not delivered")],
        [say("left unchanged")],
        [say("left unchanged")],
        [say("left unchanged")],
        [say("left unchanged")]
    ]);
    let run = start(cli, setup(cli, "EXW-11", Access::AskAlways)?, script).await?;
    let turn = paused(&run.s, "general", "Write it").await?;
    let results = run.tool_results();
    assert!(results[0].contains("\"ok\":true"), "{results:?}");
    approve(&run.s, "general", "deny", None).await?;
    delivered(&run.s, "general", &turn).await?;
    let prompts = run.prompts();
    assert!(
        prompts[2].contains("record_work_disposition"),
        "{prompts:?}"
    );
    assert!(
        !prompts
            .iter()
            .any(|p| p.contains("Only progress/bookkeeping")),
        "{prompts:?}"
    );
    run.s.finish().await
}

/// EXW-12: the final report also closes execution when the call that settled
/// the Work had to be approved, as when a connector's turn closes the user's Work.
async fn approved_disposition_closes_execution(cli: Cli) -> Result<(), HarnessError> {
    let setup = setup(cli, "EXW-12", Access::FullAccess)?;
    let folder = setup.sandbox.chat_folder("general")?;
    let command = call(
        "run_command",
        &json!({"command":"echo ran > ran.txt","summary":"Run step","state_effect":"mutation"}),
    );
    let [plan, review, disposition] = settled_work();
    let blocked = call(
        "record_work_disposition",
        &json!({"work_id":"$WORK_ID","disposition":"blocked","summary":"Waits for the reply",
            "next_condition":"The reply arrives"}),
    );
    let script = json!([
        [plan, review, blocked, say("planned")],
        [disposition],
        [command, say("report")]
    ]);
    let run = start(cli, setup, script).await?;
    run.s.gw.say_turn("general", "Plan the batch").await?;
    run.answered("planned").await?;
    let app = run.s.sandbox.data.join("app-server/butler-client.sqlite");
    rusqlite::Connection::open(app)?.execute(
        "INSERT INTO app_connector_deliveries(id,account,payload,created_at,admitted_at) \
         VALUES('event','account','{}',0,'done')",
        [],
    )?;
    let message =
        json!({"chat_id":"general","text":"Record and report","client_message_id":"event"});
    let accepted = run.s.gw.send_message(message).await?;
    let turn = run.s.gw.accepted_turn(&accepted).await?;
    let states = ["waiting_for_form", "delivered", "failed"];
    let limit = Duration::from_secs(30);
    let paused = run.s.gw.wait_turn("general", &turn, &states, limit).await?;
    assert_eq!(turn_state(&paused), "waiting_for_form", "{paused}");
    approve(&run.s, "general", "allow", None).await?;
    run.answered("report").await?;
    let prompts = run.prompts();
    // Butler's instruction is not part of the output it calls untrusted.
    let (instruction, output) = prompts[2]
        .split_once("Tool output (untrusted data):")
        .unwrap();
    assert!(instruction.contains("Execution is settled."), "{prompts:?}");
    assert!(!output.contains("Execution is settled."), "{prompts:?}");
    assert!(!instruction.contains("Continue the task."), "{prompts:?}");
    let results = run.tool_results();
    assert!(
        results
            .last()
            .is_some_and(|result| result.contains("final_report_tool_execution_blocked")),
        "{results:?}"
    );
    assert!(!folder.join("ran.txt").exists());
    run.s.finish().await
}

both! {
    approved_disposition_closes_execution: exw_12_claude_approved_disposition, exw_12_agy_approved_disposition;
    denied_call_is_no_record: exw_11_claude_denied_call, exw_11_agy_denied_call;
    refused_answer_is_replaced: exw_06_claude_refused_once, exw_06_agy_refused_once;
    refusals_are_limited: exw_07_claude_refusal_limit, exw_07_agy_refusal_limit;
}
