//! Schedule ownership caps both resumed and continued child turns.
use super::*;
use std::sync::{Arc, atomic::Ordering};

async fn next_held(script: &stub::Script) {
    tokio::time::timeout(Duration::from_secs(30), script.held.acquire())
        .await
        .unwrap()
        .unwrap()
        .forget();
}

async fn await_card(s: &Scenario, command: &str) -> Result<(), HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let cards = s.gw.approval_requests("general").await?;
        if cards
            .iter()
            .any(|c| c["approval"]["operation"]["command"] == command)
        {
            return Ok(());
        }
        assert!(
            Instant::now() < deadline,
            "missing approval for {command}: {cards:?}\n{}",
            s.agent.logs()
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

async fn answer(s: &Scenario, action: &str) -> Result<(), HarnessError> {
    crate::access_tiers::authority::approve(s, "general", action, None).await
}

async fn decide(s: &Scenario, command: &str, action: &str) -> Result<(), HarnessError> {
    await_card(s, command).await?;
    answer(s, action).await
}

async fn set_schedule_mode(s: &Scenario, id: &str, mode: &str) -> Result<(), HarnessError> {
    let path = format!("/automations/{id}");
    let reply = s.gw.patch(&path, json!({"access_mode":mode})).await?;
    assert_eq!(reply.status, 200);
    Ok(())
}

struct ScheduledChild {
    s: Scenario,
    script: Arc<stub::Script>,
    server: tokio::task::JoinHandle<()>,
    id: String,
    relation: String,
    child: String,
}

/// Creates a schedule on `general` and runs it now.
async fn run_schedule(s: &Scenario, mode: &str) -> Result<String, HarnessError> {
    let created = s.gw.post("/automations", json!({"title":"Evidence schedule","prompt_body":"Prepare evidence.",
        "target_session_id":"general","schedule_type":"once","run_at":"2099-01-01T00:00:00Z","access_mode":mode})).await?;
    assert_eq!(created.status, 201, "{created:?}");
    let id = created.data()["automation"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        s.gw.post(&format!("/automations/{id}/run"), json!({}))
            .await?
            .status,
        202
    );
    Ok(id)
}

/// A schedule run whose child is held while the model answers with the command.
async fn start_scheduled(
    start_mode: &str,
    resume_probe: bool,
) -> Result<ScheduledChild, HarnessError> {
    let (url, script, server) = stub::start(false, true).await?;
    script.tier.store(true, Ordering::SeqCst);
    script.resume_probe.store(resume_probe, Ordering::SeqCst);
    let (s, _) = setup("SS6-SCHEDULE-TIER", &url).await?;
    assert_eq!(
        s.gw.patch(
            "/sessions/general/controls",
            json!({"access_mode":"ask_first"})
        )
        .await?
        .status,
        200
    );
    let id = run_schedule(&s, start_mode).await?;
    next_held(&script).await;
    let (relation, child): (String, String) = runtime(&s)?.query_row(
        "SELECT relation_id,child_session_id FROM btcc_session_relations",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let mode: String = runtime(&s)?.query_row("SELECT json_extract(context_json,'$.executionPolicy.accessMode') FROM btcc_turns WHERE session_id=?1", [&child], |r| r.get(0))?;
    assert_eq!(
        mode, start_mode,
        "schedule controls own the child, independently of Chats controls"
    );
    Ok(ScheduledChild {
        s,
        script,
        server,
        id,
        relation,
        child,
    })
}

fn refused(script: &stub::Script, call_id: &str) -> bool {
    let requests = script.requests.lock().unwrap().clone();
    requests
        .iter()
        .flat_map(|r| r["input"].as_array().into_iter().flatten())
        .filter(|item| item["type"] == "function_call_output" && item["call_id"] == call_id)
        .filter_map(|item| serde_json::from_str::<Value>(item["output"].as_str()?).ok())
        .any(|v| !v.get("output").unwrap_or(&v)["error"].is_null())
}

fn reviewed_exists(s: &Scenario, child: &str) -> Result<bool, HarnessError> {
    let workspace: String = runtime(s)?.query_row("SELECT json_extract(context_json,'$.executionPolicy.workspacePath') FROM btcc_turns WHERE session_id=?1 ORDER BY rowid LIMIT 1", [child], |r| r.get(0))?;
    let workspace = std::path::Path::new(&workspace);
    assert!(
        workspace.is_dir(),
        "child workspace: {}",
        workspace.display()
    );
    Ok(workspace.join("reviewed").exists())
}

async fn scheduled_child(resume_mode: &str) -> Result<(), HarnessError> {
    let ScheduledChild {
        s,
        script,
        server,
        id,
        relation,
        child,
    } = start_scheduled("ask_except_reads", true).await?;
    script.release.add_permits(1);
    await_card(&s, stub::MUTATION).await?;
    set_schedule_mode(&s, &id, resume_mode).await?;
    // The answered action keeps its own admission; later calls use the lower mode.
    answer(&s, "allow").await?;
    if resume_mode == "ask_first" {
        // This observation would run without approval under the start tier.
        decide(&s, "printf next", "deny").await?;
    }
    wait_count(&s, "work_result", 1).await?;
    assert!(reviewed_exists(&s, &child)?, "the answered action must run");
    assert_eq!(s.gw.approval_requests("general").await?, [] as [Value; 0]);
    assert!(
        refused(&script, "tier-next"),
        "resumed observation must be refused under the current schedule ceiling"
    );
    // A user instruction changes attendance, while the original schedule still
    // owns the child's access ceiling.
    assert_eq!(
        s.gw.patch(
            &format!("/automations/{id}"),
            json!({"access_mode":"read_only"})
        )
        .await?
        .status,
        200
    );
    *script.relation.lock().unwrap() = relation;
    let followup =
        s.gw.say_turn("general", "Check the evidence again.")
            .await?;
    s.gw.wait_terminal("general", &followup, Duration::from_secs(30))
        .await?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let modes: Vec<String> = runtime(&s)?.prepare("SELECT json_extract(context_json,'$.executionPolicy.accessMode') FROM btcc_turns WHERE session_id=?1 ORDER BY rowid")?
            .query_map([&child], |r| r.get(0))?.collect::<Result<_, _>>()?;
        if modes.len() >= 2 {
            assert_eq!(modes[1], "read_only");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "continued child did not start\n{}",
            s.agent.logs()
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    s.finish().await?;
    server.abort();
    Ok(())
}

/// The schedule changes while the model is still answering with the command.
async fn change_mid_answer(start_mode: &str, mode: &str) -> Result<ScheduledChild, HarnessError> {
    let run = start_scheduled(start_mode, false).await?;
    set_schedule_mode(&run.s, &run.id, mode).await?;
    run.script.release.add_permits(1);
    Ok(run)
}

#[tokio::test]
async fn schedule_lower_to_ask_first_caps_resumed_and_continued_children()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    scheduled_child("ask_first").await
}

#[tokio::test]
async fn schedule_lower_to_read_only_caps_resumed_and_continued_children()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    scheduled_child("read_only").await
}

#[tokio::test]
async fn schedule_lowered_mid_answer_refuses_the_next_command() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let run = change_mid_answer("auto", "read_only").await?;
    wait_count(&run.s, "work_result", 1).await?;
    assert_eq!(
        run.s.gw.approval_requests("general").await?,
        [] as [Value; 0]
    );
    assert!(
        refused(&run.script, "tier-command"),
        "the command must be refused under the schedule's lowered permission"
    );
    assert!(!reviewed_exists(&run.s, &run.child)?);
    run.s.finish().await?;
    run.server.abort();
    Ok(())
}

#[tokio::test]
async fn schedule_raised_mid_answer_keeps_the_starting_permission() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let run = change_mid_answer("ask_except_reads", "full_access").await?;
    decide(&run.s, stub::MUTATION, "deny").await?;
    wait_count(&run.s, "work_result", 1).await?;
    assert!(!reviewed_exists(&run.s, &run.child)?);
    run.s.finish().await?;
    run.server.abort();
    Ok(())
}

#[tokio::test]
async fn schedule_lowered_from_full_access_asks_and_runs_under_the_lower_mode()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    let run = change_mid_answer("full_access", "ask_first").await?;
    await_card(&run.s, stub::MUTATION).await?;
    let stored: String = runtime(&run.s)?.query_row(
        "SELECT execution_access_mode FROM btcc_authority_requests WHERE decision='pending'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(stored, "ask_first");
    answer(&run.s, "allow").await?;
    wait_count(&run.s, "work_result", 1).await?;
    assert!(reviewed_exists(&run.s, &run.child)?);
    run.s.finish().await?;
    run.server.abort();
    Ok(())
}

/// The schedule is lowered to read-only while its own run answers with a
/// command, sent as an observation inside or outside the sandbox.
async fn lowered_own_run(observation: bool) -> Result<(), HarnessError> {
    let (url, script, server) = stub::start(true, false).await?;
    script.parent_hold.store(true, Ordering::SeqCst);
    script
        .uncontained_observation
        .store(observation, Ordering::SeqCst);
    let (s, _) = setup("SS6-SCHEDULE-ROOT", &url).await?;
    let id = run_schedule(&s, "full_access").await?;
    tokio::time::timeout(Duration::from_secs(30), script.parent_held.acquire())
        .await
        .unwrap()
        .unwrap()
        .forget();
    set_schedule_mode(&s, &id, "read_only").await?;
    script.parent_release.add_permits(1);
    let deadline = Instant::now() + Duration::from_secs(90);
    let run = loop {
        let reply = s.gw.get(&format!("/automations/{id}/runs")).await?;
        if let Some(run) = reply.data()["runs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["state"] == "succeeded")
        {
            break run.clone();
        }
        assert!(Instant::now() < deadline, "{reply:?}\n{}", s.agent.logs());
        tokio::time::sleep(Duration::from_millis(25)).await;
    };
    let turn = run["turn_id"].as_str().unwrap();
    let finished =
        s.gw.wait_terminal("general", turn, Duration::from_secs(30))
            .await?;
    assert_eq!(finished["state"], "delivered", "{finished}");
    assert!(
        refused(&script, "action-0"),
        "the schedule's own command must be refused under the lowered permission"
    );
    assert_eq!(s.gw.approval_requests("general").await?, [] as [Value; 0]);
    if observation {
        let workspace: String = runtime(&s)?.query_row("SELECT json_extract(context_json,'$.executionPolicy.workspacePath') FROM btcc_turns WHERE turn_id=?1", [turn], |r| r.get(0))?;
        let workspace = std::path::Path::new(&workspace);
        assert!(workspace.is_dir(), "run workspace: {}", workspace.display());
        assert!(!workspace.join("reviewed").exists());
    }
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn lowering_reaches_the_schedules_own_run() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    lowered_own_run(false).await
}

#[tokio::test]
async fn lowering_refuses_the_schedules_own_uncontained_observation() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    lowered_own_run(true).await
}
