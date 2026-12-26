//! A restored turn has exactly the outside-content mark its live calls gave:
//! none from a call that never ran, one from an approved read beyond the
//! project.

use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use butler_e2e::e2e::{
    HarnessError,
    gateway::turn_state,
    scenario::{Access, Scenario},
};
use butler_platform::command_sandbox::POSIX_SHELL;
use serde_json::{Value, json};

use super::retry::{
    Model, crash_and_retry, direct, invoke, long_query, mock_search, ran, reaches, said,
};
use crate::access_tiers::{approve, paused};

const PROMPT: &str = "Look around, then search";
const DENIED: &str = "Reading pages is off.";

fn search() -> Option<Value> {
    Some(invoke("web_search", &json!({ "query": long_query() })))
}

fn web_read() -> Option<Value> {
    Some(invoke(
        "web_read",
        &json!({ "url": "https://example.com/page" }),
    ))
}

/// A user hook that refuses every page read.
fn deny_web_read(s: &Scenario) -> Result<(), HarnessError> {
    let name = if POSIX_SHELL { "print.sh" } else { "print.cmd" };
    let script = s.sandbox.home.join(name);
    let fixtures = butler_e2e::e2e::binary::crate_root().join("tests/e2e/hooks");
    std::fs::copy(fixtures.join(name), &script)?;
    let script = script.to_string_lossy();
    let args = if POSIX_SHELL {
        json!(["sh", script])
    } else {
        json!(["cmd.exe", "/d", "/s", "/c", script])
    };
    let hook = json!({"id":"no-pages","event":"PreToolUse","type":"command","args":args,
        "env":{"HOOK_TEXT":json!({"decision":"deny","reason":DENIED}).to_string()},"match":{"tools":["web_read"]},
        "timeout_ms":10000});
    std::fs::write(
        s.sandbox.data.join("hooks.json"),
        json!({"version":1,"hooks":[hook]}).to_string(),
    )?;
    Ok(())
}

/// The turn ends without asking about its web search.
async fn searched_without_a_card(
    s: &mut Scenario,
    model: &Model,
    turn: &str,
) -> Result<(), HarnessError> {
    // The turn may still show the card just answered.
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        s.supervise().await?;
        let cards = s.gw.approval_requests("general").await?;
        assert!(cards.is_empty(), "{cards:?}");
        if let Ok(Some(value)) = s.gw.turn("general", turn).await
            && turn_state(&value) == "delivered"
        {
            break;
        }
        assert!(Instant::now() < deadline, "{turn} was not delivered");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    ran(s, turn, "web_search").await?;
    assert!(model.last_request().contains("web_search"));
    Ok(())
}

/// RET-04: a page read a hook refused brought nothing in, also after a retry.
#[tokio::test]
async fn ret_04_retry_after_a_denied_call_stays_clean() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut s, model, server) = direct("RET-04", Access::Auto).await?;
    mock_search(&s)?;
    deny_web_read(&s)?;
    model.push([web_read(), None]);
    let turn = s.gw.say_turn("general", PROMPT).await?;
    ran(&s, &turn, "web_read").await?;
    model.drained().await;
    assert!(model.last_request().contains(DENIED));
    model.push([search()]);
    crash_and_retry(&mut s, &turn).await?;
    searched_without_a_card(&mut s, &model, &turn).await?;
    server.abort();
    s.finish().await
}

/// RET-05: nor after the turn resumes from another call's card.
#[tokio::test]
async fn ret_05_resume_after_a_denied_call_stays_clean() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut s, model, server) = direct("RET-05", Access::Auto).await?;
    mock_search(&s)?;
    deny_web_read(&s)?;
    let outside = s.sandbox.home.join("made.txt");
    let write = invoke("write_file", &json!({"path":outside, "content":"made"}));
    model.push([web_read(), Some(write), search(), Some(said("searched"))]);
    let turn = paused(&s, "general", PROMPT).await?;
    approve(&s, "general", "allow", None).await?;
    searched_without_a_card(&mut s, &model, &turn).await?;
    server.abort();
    s.finish().await
}

/// Approves `read` of a file outside the project, stops the agent, and lets the
/// restarted turn go on to a long web search.
async fn retried_after_approved(
    name: &str,
    read: impl Fn(&Path) -> Value,
    tool: &str,
) -> Result<(), HarnessError> {
    let (mut s, model, server) = direct(name, Access::Auto).await?;
    mock_search(&s)?;
    let outside = s.sandbox.home.join("outside.txt");
    std::fs::write(&outside, "outside-marker")?;
    model.push([Some(read(&outside)), None]);
    let turn = paused(&s, "general", PROMPT).await?;
    approve(&s, "general", "allow", None).await?;
    ran(&s, &turn, tool).await?;
    model.drained().await;
    // The read reached the file.
    assert!(model.last_request().contains("outside-marker"));
    model.push([search()]);
    // A turn resumed from a card is run again by the restart itself.
    s.crash_and_restart().await?;
    assert_asked(&mut s, &model, &turn).await?;
    server.abort();
    s.finish().await
}

/// The retried turn asks before its search, because the turn had read outside.
async fn assert_asked(
    s: &mut Scenario,
    model: &Arc<Model>,
    turn: &str,
) -> Result<(), HarnessError> {
    reaches(s, turn, &["waiting_for_form", "delivered"]).await?;
    let cards = s.gw.approval_requests("general").await?;
    assert_eq!(cards.len(), 1, "{cards:?} {}", model.last_request());
    assert_eq!(cards[0]["reason"], "authority.taintReason", "{cards:?}");
    Ok(())
}

/// RET-06: an approved read outside the project stays outside content.
#[tokio::test]
async fn ret_06_retry_keeps_the_mark_of_an_outside_read() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let read = |path: &Path| invoke("read_file", &json!({"requests":[{"path":path}]}));
    retried_after_approved("RET-06", read, "read_file").await
}

/// RET-07: so does an approved command that read outside.
#[tokio::test]
async fn ret_07_retry_keeps_the_mark_of_an_outside_command() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let read = |path: &Path| {
        let program = if POSIX_SHELL { "cat" } else { "type" };
        let command = format!("{program} \"{}\"", path.display());
        invoke(
            "run_command",
            &json!({"command":command,"sandbox":"none","summary":"Read file",
                "state_effect":"read_only"}),
        )
    };
    retried_after_approved("RET-07", read, "run_command").await
}

/// RET-08: a read inside the project leaves a retried turn clean.
#[tokio::test]
async fn ret_08_retry_after_a_project_read_stays_clean() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut s, model, server) = direct("RET-08", Access::Auto).await?;
    mock_search(&s)?;
    let read = invoke("read_file", &json!({"requests":[{"path":"one.txt"}]}));
    model.push([Some(read), None]);
    let turn = s.gw.say_turn("general", PROMPT).await?;
    ran(&s, &turn, "read_file").await?;
    model.drained().await;
    model.push([search()]);
    crash_and_retry(&mut s, &turn).await?;
    searched_without_a_card(&mut s, &model, &turn).await?;
    server.abort();
    s.finish().await
}
