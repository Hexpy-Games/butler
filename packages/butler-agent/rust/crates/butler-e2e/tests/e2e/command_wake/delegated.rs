//! A delegated wake is handed up to the conversation that can receive it.
use super::*;
use crate::access_tiers::authority::{approve, assert_counts, delivered};
use std::path::Path;

const RESULT: &str = "Delegated result";
const STEWARD: &str = "You run one delegated Work for Butler";
const CORRECTION: &str = "The child cannot be woken; this conversation can.";

#[tokio::test]
async fn a_steward_hands_its_wake_to_the_conversation() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server) = scenario("WAKE-CHILD", Access::FullAccess).await?;
    let folder = s.sandbox.chat_folder("general")?;
    let steward_go = folder.join("steward-go");
    let worker_go = folder.join("worker-go");
    let watch = format!(
        "{}; echo ready; exec sleep 300",
        gate_for(&folder.join("go"))
    );
    let child = start("child-wake", &watch, &json!({"wake":"output"}));
    let args: Value = serde_json::from_str(child["arguments"].as_str().unwrap())?;
    steward_rounds(&script, &steward_go, &worker_go, child, &args);
    delegate(&s, &script).await?;
    wait_request(&script, |request| {
        user_request(request).starts_with("role: steward")
    })
    .await;
    let db = read_only(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let work: String = db.query_row(
        "SELECT json_extract(packet_json,'$.parent_work_ref.work_id') FROM btcc_subsession_delegations WHERE json_extract(packet_json,'$.child_role')='steward'",
        [], |row| row.get(0),
    )?;
    app_rounds(&script, &work, &steward_go, &args);
    std::fs::write(&steward_go, "")?;
    let request = wait_request(&script, |request| user_request(request).starts_with(RESULT)).await;
    let refused = output(&script, "child-wake");
    assert_eq!(refused["reason"], "wake_unavailable");
    assert!(
        refused["recovery"]
            .as_str()
            .unwrap()
            .contains("capability_handoff")
    );
    assert_eq!(count(&s, OPEN)?, 0);
    let prompt = matching::turn_prompt(&request);
    let encoded = prompt
        .lines()
        .find_map(|line| line.strip_prefix("capability_handoff: "))
        .unwrap();
    let handed: Value = serde_json::from_str(encoded)?;
    assert_eq!(
        handed["requested_action"],
        json!({"tool_name":"run_command","arguments":args})
    );
    std::fs::write(&steward_go, "continue")?;
    let last = wait_request(&script, |request| has_output(request, "app-watch")).await;
    assert_eq!(last.to_string().matches(CORRECTION).count(), 1);
    assert_eq!(output(&script, "app-watch")["exited"], false);
    assert!(output(&script, "app-watch")["note"].is_string());
    let unrelated: Value = serde_json::from_str(&raw_output(&script, "unrelated"))?;
    assert_eq!(unrelated["output"]["exit_code"], 0);
    assert!(unrelated["output"]["note"].is_null());
    let started: i64 = db.query_row(
        "SELECT count(*) FROM btcc_guided_tool_calls WHERE tool_name='run_command' AND json_extract(arguments_json,'$.wake') IS NOT NULL AND json_extract(result_json,'$.job_id') IS NOT NULL",
        [], |row| row.get(0),
    )?;
    assert_eq!(started, 1);
    release(&s)?;
    let woken = wait_woken(&script, 1).await;
    assert_eq!(events(&woken[0])["commands"][0]["lines"], json!(["ready"]));
    settled(&s).await?;
    assert_eq!(command_counts(&s).await?, [1]);
    script.rounds.lock().unwrap().remove(RESULT);
    std::fs::write(&worker_go, "")?;
    assert_no_repeated_handoff(&db, &watch).await?;
    settled(&s).await?;
    let listed = s.gw.get("/sessions/general/background-commands").await?;
    assert_eq!(listed.status, 200, "{}", listed.text);
    assert_eq!(listed.data()["commands"].as_array().unwrap().len(), 1);
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn a_worker_hands_its_wake_up_and_the_user_declines() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server) = scenario("WAKE-WORKER", Access::FullAccess).await?;
    let worker_go = s.sandbox.chat_folder("general")?.join("worker-go");
    let command = "exec sleep 300";
    let child = start("worker-wake", command, &json!({"wake":"exit"}));
    let args: Value = serde_json::from_str(child["arguments"].as_str().unwrap())?;
    worker_rounds(&script, &worker_go, child, &args);
    delegate(&s, &script).await?;
    wait_request(&script, |request| {
        user_request(request).starts_with("role: worker")
    })
    .await;
    let narrowed =
        s.gw.patch(
            "/sessions/general/controls",
            json!({"access_mode":"ask_first"}),
        )
        .await?;
    assert_eq!(narrowed.status, 200, "{}", narrowed.text);
    std::fs::write(&worker_go, "")?;
    let deadline = Instant::now() + Duration::from_secs(30);
    let cards = loop {
        let cards = s.gw.approval_requests("general").await?;
        if !cards.is_empty() {
            break cards;
        }
        assert!(
            Instant::now() < deadline,
            "no approval for the handed-off command"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert!(raw_output(&script, "granted-tool").contains("capability_handoff_rejected"));
    let steward = requests(&script)
        .into_iter()
        .find(|request| {
            user_request(request).starts_with(RESULT)
                && request["instructions"]
                    .as_str()
                    .unwrap_or_default()
                    .contains(STEWARD)
        })
        .unwrap();
    assert!(matching::turn_prompt(&steward).contains("This session cannot be woken either."));
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(cards[0]["approval"]["operation"]["command"], command);
    let id = cards[0]["source_turn_id"].as_str().unwrap();
    assert_no_jobs(&s).await?;
    approve(&s, "general", "deny", None).await?;
    delivered(&s, "general", id).await?;
    assert_counts(&s, id, 1, 0)?;
    wait_request(&script, |request| has_output(request, "app-watch")).await;
    assert!(
        requests(&script)
            .iter()
            .all(|request| !request.to_string().contains(CORRECTION))
    );
    assert_no_jobs(&s).await?;
    s.finish().await?;
    server.abort();
    Ok(())
}

async fn delegate(s: &Scenario, script: &Script) -> Result<(), HarnessError> {
    let prompt = "Hand off the watch.";
    script.rounds.lock().unwrap().insert(
        prompt.into(),
        vec![call(
            "handoff",
            "delegate_to_steward",
            &json!({"request":prompt,"checks":["Watch started"],"safe_title":"Watch"}),
        )],
    );
    s.gw.say_turn("general", prompt).await?;
    Ok(())
}

fn plan(mode: &str) -> Value {
    call(
        "plan",
        "replace_work_plan",
        &json!({"objective":"Watch for output","execution_mode":mode,
        "checks":["Watch started"],"actions":[{"action_key":"watch","description":"Watch for output","dependency_keys":[]}]}),
    )
}

fn review() -> Value {
    call(
        "review",
        "record_work_review",
        &json!({"subject":"plan","verdict":"accept","summary":"Ready"}),
    )
}

fn delegate_worker() -> Value {
    call(
        "worker",
        "delegate_to_worker",
        &json!({"action_key":"watch","objective":"Check status",
        "task":{"scope":{"paths":["tasks/watch"]},"output":{"format":"text","fields":["summary"]}},
        "acceptance_criteria":["Status checked"],"implementation_brief":"Check and report status."}),
    )
}

fn handoff(id: &str, args: &Value) -> Value {
    call(
        id,
        "record_work_disposition",
        &json!({"work_id":"{{WORK}}","disposition":"blocked",
        "summary":"The watch still needs to start.","action_updates":[{"action_key":"watch","status":"blocked"}],
        "remaining_actions":["watch"],"capability_handoff":{"code":"capability_unavailable_in_child",
            "requested_action":{"tool_name":"run_command","arguments":args}}}),
    )
}

fn gate_for(path: &Path) -> String {
    format!("while [ ! -f '{}' ]; do sleep 0.2; done", path.display())
}

fn foreground(id: &str, command: &str) -> Value {
    call(
        id,
        "run_command",
        &json!({"command":command,"summary":"Check status","state_effect":"read_only"}),
    )
}

fn steward_rounds(
    script: &Script,
    steward_go: &Path,
    worker_go: &Path,
    child: Value,
    args: &Value,
) {
    let mut repeated_args = args.clone();
    repeated_args["summary"] = json!("Watch for new output");
    script.rounds.lock().unwrap().extend([
        (
            "role: steward".into(),
            vec![
                plan("workers"),
                review(),
                foreground("steward-gate", &gate_for(steward_go)),
                delegate_worker(),
                child,
                handoff("steward-blocked", args),
            ],
        ),
        (
            "role: worker".into(),
            vec![
                foreground("worker-gate", &gate_for(worker_go)),
                plan("direct"),
                review(),
                call(
                    "worker-blocked",
                    "record_work_disposition",
                    &json!({"work_id":"{{WORK}}","disposition":"blocked",
                        "summary":"The watch still needs to start.","next_condition":"Start the watch.",
                        "action_updates":[{"action_key":"watch","status":"blocked"}],"remaining_actions":["watch"]}),
                ),
            ],
        ),
        (
            "Steward result".into(),
            vec![
                call(
                    "checkpoint",
                    "record_work_checkpoint",
                    &json!({"public_summary":"Worker reported."}),
                ),
                handoff("steward-blocked", &repeated_args),
            ],
        ),
    ]);
}

fn worker_rounds(script: &Script, worker_go: &Path, child: Value, args: &Value) {
    let mut no_wake = args.clone();
    no_wake.as_object_mut().unwrap().remove("wake");
    script.rounds.lock().unwrap().extend([
        (
            "role: steward".into(),
            vec![
                plan("workers"),
                review(),
                delegate_worker(),
                call("wait", "wait_for_worker", &json!({})),
            ],
        ),
        (
            "role: worker".into(),
            vec![
                foreground("worker-gate", &gate_for(worker_go)),
                plan("direct"),
                review(),
                child,
                handoff("granted-tool", &no_wake),
                handoff("worker-blocked", args),
            ],
        ),
        (
            "Steward result".into(),
            vec![
                call(
                    "checkpoint",
                    "record_work_checkpoint",
                    &json!({"public_summary":"Worker reported."}),
                ),
                handoff("steward-blocked", args),
            ],
        ),
        (RESULT.into(), vec![call("app-watch", "run_command", args)]),
    ]);
}

fn app_rounds(script: &Script, work: &str, steward_go: &Path, args: &Value) {
    let unrelated = format!(
        "while [ \"$(cat '{}')\" != continue ]; do sleep 0.2; done; echo checked",
        steward_go.display(),
    );
    script.rounds.lock().unwrap().insert(RESULT.into(), vec![
        call("continue", "continue_work", &json!({"work_id":work})),
        plan("direct"), review(), foreground("unrelated", &unrelated),
        call("app-blocked", "record_work_disposition", &json!({"work_id":work,"disposition":"blocked",
            "summary":"The watch still needs to start.","next_condition":"Start the watch.",
            "action_updates":[{"action_key":"watch","status":"blocked"}],"remaining_actions":["watch"]})),
        json!({"type":"message","id":"before-watch","role":"assistant","status":"completed",
            "content":[{"type":"output_text","text":"The watch is pending.","annotations":[]}]}),
        call("app-watch", "run_command", args),
    ]);
}

fn has_output(request: &Value, call_id: &str) -> bool {
    request["input"].as_array().is_some_and(|items| {
        items
            .iter()
            .any(|item| item["type"] == "function_call_output" && item["call_id"] == call_id)
    })
}

async fn wait_request(script: &Script, predicate: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(request) = requests(script).into_iter().find(&predicate) {
            return request;
        }
        assert!(Instant::now() < deadline, "model request did not arrive");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn assert_no_repeated_handoff(db: &Connection, watch: &str) -> Result<(), HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let (results, handoffs): (i64, i64) = db.query_row(
            "SELECT count(*), coalesce(sum(instr(input_json,'capability_handoff:')>0),0) FROM btcc_subsession_outbox WHERE json_extract(input_json,'$.route')='butler_app' AND status='delivered'",
            [], |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        if results >= 2 {
            assert_eq!((results, handoffs), (2, 1));
            let text: String = db.query_row(
                "SELECT json_extract(input_json,'$.text') FROM btcc_subsession_outbox WHERE json_extract(input_json,'$.route')='butler_app' AND status='delivered' AND instr(json_extract(input_json,'$.text'),char(10)||'capability_handoff: ')=0",
                [], |row| row.get(0),
            )?;
            assert!(text.contains(
                "This child already handed over this wake command in an earlier result: "
            ));
            assert!(text.contains(&serde_json::to_string(watch)?));
            assert!(!text.contains("Resolve this blocker"));
            assert!(!text.contains("\nreason: "));
            return Ok(());
        }
        assert!(Instant::now() < deadline, "no second steward result");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn assert_no_jobs(s: &Scenario) -> Result<(), HarnessError> {
    let listed = s.gw.get("/sessions/general/background-commands").await?;
    assert_eq!(listed.status, 200, "{}", listed.text);
    assert_eq!(listed.data()["commands"], json!([]));
    assert_eq!(count(s, OPEN)?, 0);
    Ok(())
}
