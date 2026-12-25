//! A claude process that stays after its result line.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use butler_e2e::e2e::{
    HarnessError,
    gateway::turn_state,
    scenario::{Access, Scenario, Setup},
};
use butler_platform::process_control::{Liveness, liveness};
use serde_json::json;

use super::{claude_model, finished, logged, reply, start_claude, tools::gone};

/// A scenario whose first claude stays after its result until the returned
/// file exists; its later ones answer `next`, one each.
async fn start(name: &str, next: &[&str]) -> Result<(Scenario, PathBuf, PathBuf), HarnessError> {
    let setup = Setup::new(name)?
        .access(Access::FullAccess)
        .without_credential()
        .model(claude_model());
    let release = setup.sandbox.home.join("release-claude");
    let mut script = vec![json!([{ "linger_until": release }, { "say": "first" }])];
    script.extend(next.iter().map(|say| json!([{ "say": say }])));
    let (s, log_path) = start_claude(setup, json!(script)).await?;
    Ok((s, log_path, release))
}

/// Runs the first turn of `general`, delivered while its claude still runs;
/// returns the turn and that process.
async fn answered_and_running(
    s: &Scenario,
    log_path: &Path,
) -> Result<(String, u32), HarnessError> {
    let (turn_id, turn) = finished(s, "First").await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}\n{}", s.agent.logs());
    let pid = logged(log_path, "pid")?[0].parse().expect("claude pid");
    assert_eq!(
        liveness(pid),
        Liveness::Running,
        "the turn waited for claude"
    );
    Ok((turn_id, pid))
}

/// Sends a follow-up in `general` and returns it once it is running.
async fn running_follow_up(s: &Scenario) -> Result<String, HarnessError> {
    let turn_id = s.gw.say_turn("general", "Follow up").await?;
    s.gw.wait_turn(
        "general",
        &turn_id,
        &["thinking", "streaming"],
        Duration::from_secs(30),
    )
    .await?;
    Ok(turn_id)
}

/// CLA-14: a turn ends at claude's result. The session's next turn launches
/// only once that process is gone, and resumes it; another chat does not wait.
#[tokio::test]
async fn cla_14_only_the_same_session_waits_for_the_exit() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, log_path, release) = start("CLA-14", &["other", "second"]).await?;
    let created =
        s.gw.post("/sessions", json!({"kind":"chat","title":"Other"}))
            .await?;
    assert_eq!(created.status, 201, "{}", created.text);
    let other = created.data()["session"]["id"]
        .as_str()
        .expect("session id")
        .to_owned();

    let (first, pid) = answered_and_running(&s, &log_path).await?;
    let turn_id = s.gw.say_turn(&other, "Second chat").await?;
    let turn =
        s.gw.wait_terminal(&other, &turn_id, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}\n{}", s.agent.logs());
    let turn_id = running_follow_up(&s).await?;
    // Time in which a follow-up that did not wait would have launched claude.
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(logged(&log_path, "pid")?.len(), 2, "the follow-up launched");
    std::fs::write(release, "")?;

    let turn =
        s.gw.wait_terminal("general", &turn_id, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}\n{}", s.agent.logs());
    assert_eq!(reply(&s, &turn_id).await?, "second");
    assert_eq!(reply(&s, &first).await?, "first");

    let log = std::fs::read_to_string(&log_path)?;
    let order: Vec<&str> = log
        .lines()
        .filter(|line| *line == "launch" || line.starts_with("exited="))
        .collect();
    let exited = format!("exited={pid}");
    assert_eq!(order, ["launch", "launch", &exited, "launch"], "{log}");
    assert_eq!(
        logged(&log_path, "argv_resume")?,
        ["none", "none", "fake-session-1"]
    );
    s.finish().await
}

/// CLA-15: a follow-up waiting for an earlier claude can be stopped, and
/// stopping the agent leaves no claude behind.
#[tokio::test]
async fn cla_15_stops_while_claude_is_still_exiting() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut s, log_path, _) = start("CLA-15", &["should-not-launch"]).await?;
    let (_, pid) = answered_and_running(&s, &log_path).await?;

    let turn_id = running_follow_up(&s).await?;
    let stop =
        s.gw.post(&format!("/turns/{turn_id}/cancel"), json!({}))
            .await?;
    assert_eq!(stop.status, 202, "{}", stop.text);
    let turn =
        s.gw.wait_terminal("general", &turn_id, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&turn), "cancelled", "{turn}\n{}", s.agent.logs());
    assert_eq!(
        liveness(pid),
        Liveness::Running,
        "the stop waited for claude"
    );
    assert_eq!(logged(&log_path, "pid")?.len(), 1);

    s.agent.terminate().await?;
    gone(pid).await;
    s.finish().await
}
