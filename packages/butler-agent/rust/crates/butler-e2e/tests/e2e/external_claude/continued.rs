//! EC-01 to EC-04: copying a prior Steward's Claude session and recovering a missing session.

use butler_e2e::e2e::git::project;

use crate::external_work::{
    support::{Cli, External, setup, start},
    waiting::{call, completed, delegate, delegate_worker, plan, review, say, settled_work},
};

use super::{
    Access, HarnessError, Setup, claude_model, finished, logged, reply, start_claude, turn_state,
};
use serde_json::json;

const FIRST: &str = "Verify the batch";
const SECOND: &str = "Verify the next batch";
const NOTE: &str = "You did the earlier assignment";

async fn follow_up(name: &str, project_name: Option<&str>) -> Result<External, HarnessError> {
    let setup = setup(Cli::Claude, name, Access::FullAccess)?;
    let release = setup.sandbox.home.join("release");
    let first_steward = [settled_work().as_slice(), &[say("first Steward finished")]].concat();
    let script = json!([
        [delegate(FIRST), say("chat interim")],
        first_steward,
        [say("first answer")],
        [call("delegate_to_steward", &json!({
            "request": SECOND, "checks": ["Evidence verified"], "safe_title": SECOND,
            "previous_relation_id": "$RELATION_ID",
        })), say("chat interim")],
        [plan("workers"), review(), delegate_worker(), call("wait_for_worker", &json!({})),
            call("list_todo_list", &json!({})), say("steward interim")],
        [plan("direct"), review(), { "wait_for": release }, completed(), say("worker finished")],
        [completed(), say("second Steward finished")],
        [say("second answer")]
    ]);
    let run = start(Cli::Claude, setup, script).await?;
    let chat = if let Some(name) = project_name {
        let (project_id, _) = project(&run.s, name).await?;
        let created = run
            .s
            .gw
            .post(
                "/sessions",
                json!({
                    "kind": "project", "project_id": project_id, "workspace_mode": "local",
                }),
            )
            .await?;
        assert_eq!(created.status, 201, "{}", created.text);
        created.data()["session"]["id"].as_str().unwrap().to_owned()
    } else {
        "general".to_owned()
    };
    run.s.gw.say_turn(&chat, FIRST).await?;
    run.until(
        "SELECT EXISTS(SELECT 1 FROM btcc_turns WHERE semantic_state='delivered'
         AND json_extract(final_payload_json,'$.content')='first answer')",
    )
    .await?;
    run.s.gw.say_turn(&chat, SECOND).await?;
    run.until(
        "SELECT EXISTS(SELECT 1 FROM btcc_turns WHERE session_id LIKE '%steward%'
         AND suspension_reason='waiting_for_worker')",
    )
    .await?;
    std::fs::write(&release, "")?;
    run.until(
        "SELECT EXISTS(SELECT 1 FROM btcc_turns WHERE semantic_state='delivered'
         AND json_extract(final_payload_json,'$.content')='second answer')
         AND (SELECT count(*) FROM btcc_steward_results WHERE status='success')=3",
    )
    .await?;
    Ok(run)
}

#[tokio::test]
async fn ec_01_ec_02_follow_up_forks_and_then_resumes_the_copy() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let run = follow_up("EC-01-02", Some("Batch project")).await?;
    let lines = run.lines();
    let resumes: Vec<_> = lines
        .iter()
        .filter_map(|line| line.strip_prefix("argv_resume="))
        .collect();
    let forks: Vec<_> = lines
        .iter()
        .filter_map(|line| line.strip_prefix("argv_fork="))
        .collect();
    assert_eq!(
        &resumes[4..7],
        ["fake-session-2", "none", "fake-session-2-copy"]
    );
    assert_eq!(&forks[4..7], ["true", "false", "false"]);
    let prompts = run.prompts();
    assert!(
        prompts[4].starts_with(NOTE) && prompts[4].contains(SECOND),
        "{}",
        prompts[4]
    );
    run.s.finish().await
}

#[tokio::test]
async fn ec_03_follow_up_in_a_different_workspace_starts_fresh() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let run = follow_up("EC-03", None).await?;
    let lines = run.lines();
    let resume = lines
        .iter()
        .filter_map(|line| line.strip_prefix("argv_resume="))
        .nth(4);
    assert_eq!(resume, Some("none"));
    let prompts = run.prompts();
    assert!(!prompts[4].contains(NOTE), "{}", prompts[4]);
    run.s.finish().await
}

#[tokio::test]
async fn ec_04_missing_claude_session_restarts_with_history() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = Setup::new("EC-04")?
        .without_credential()
        .model(claude_model());
    let gone = setup.sandbox.home.join("gone");
    let script = json!([
        [say("first reply")],
        [say("second reply")],
        [say("third reply")]
    ]);
    let (s, log) = start_claude(
        setup.env("FAKE_CLAUDE_GONE", gone.to_string_lossy()),
        script,
    )
    .await?;
    let first = "Remember that the batch is blue.";
    let (_, turn) = finished(&s, first).await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    std::fs::write(&gone, "fake-session-1\n")?;
    let (id, turn) = finished(&s, &"What colour is the batch? ".repeat(6000)).await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    assert_eq!(reply(&s, &id).await?, "second reply");
    let prompts = logged(&log, "prompt_blocks")?;
    assert!(prompts[1].contains(first), "{}", prompts[1]);
    let (_, turn) = finished(&s, "Say it again.").await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    assert_eq!(
        logged(&log, "argv_resume")?,
        ["none", "fake-session-1", "none", "fake-session-2"]
    );
    s.finish().await
}
