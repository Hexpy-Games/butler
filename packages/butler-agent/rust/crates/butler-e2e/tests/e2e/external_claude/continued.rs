//! EC-01 to EC-04: copying a prior Steward's Claude session and recovering a missing session.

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

/// `butler`: Butler started the first assignment itself, and that one read outside text.
async fn follow_up(name: &str, named: bool, butler: bool) -> Result<External, HarnessError> {
    let setup = setup(Cli::Claude, name, Access::FullAccess)?;
    let release = setup.sandbox.home.join("release");
    let read = call(
        "run_command",
        &json!({"command":"echo news","summary":"Check news","state_effect":"remote_observation"}),
    );
    let reads = if butler { vec![read] } else { Vec::new() };
    let first_steward = [
        &reads,
        settled_work().as_slice(),
        &[say("first Steward finished")],
    ]
    .concat();
    let mut second_delegation = delegate(SECOND);
    if named {
        second_delegation["call"]["arguments"]["previous_relation_id"] = json!("$RELATION_ID");
    }
    let script = json!([
        [delegate(FIRST), say("chat interim")],
        first_steward,
        [say("first answer")],
        [second_delegation, say("chat interim")],
        [plan("workers"), review(), delegate_worker(), call("wait_for_worker", &json!({})),
            call("list_todo_list", &json!({})), say("steward interim")],
        [plan("direct"), review(), { "wait_for": release }, completed(), say("worker finished")],
        [completed(), say("second Steward finished")],
        [say("second answer")]
    ]);
    let run = start(Cli::Claude, setup, script).await?;
    if butler {
        crate::butler_step::step(&run.s, "general", FIRST, false).await?;
    } else {
        run.s.gw.say_turn("general", FIRST).await?;
    }
    run.until(
        "SELECT EXISTS(SELECT 1 FROM btcc_turns WHERE semantic_state='delivered'
         AND json_extract(final_payload_json,'$.content')='first answer')",
    )
    .await?;
    run.s.gw.say_turn("general", SECOND).await?;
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
    let run = follow_up("EC-01-02", true, false).await?;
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
async fn ec_03_new_work_that_names_no_earlier_work_starts_fresh() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    starts_fresh(follow_up("EC-03", false, false).await?).await
}

/// The copy would hand over text the delegating turn itself was not shown.
#[tokio::test]
async fn a_follow_up_to_work_that_read_outside_for_butler_starts_fresh() -> Result<(), HarnessError>
{
    butler_e2e::gate!();
    starts_fresh(follow_up("EC-OUTSIDE", true, true).await?).await
}

async fn starts_fresh(run: External) -> Result<(), HarnessError> {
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
