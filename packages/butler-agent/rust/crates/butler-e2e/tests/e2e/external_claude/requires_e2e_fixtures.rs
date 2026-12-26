//! A stop accepted while an external turn is held at a named point, and what a
//! stopped claude turn keeps.

use std::time::Duration;

use butler_e2e::e2e::{
    HarnessError,
    binary::fixture_binary,
    config::ModelChoice,
    events::LiveEvents,
    gateway::turn_state,
    nonce,
    scenario::{Access, Scenario, Setup},
};
use serde_json::json;
use tokio::io::AsyncWriteExt;

use super::start_claude;
use super::tools::{command, setup};
use crate::stop_barrier::Barrier;

async fn stop(s: &Scenario, turn: &str) -> Result<(), HarnessError> {
    let reply =
        s.gw.post(&format!("/turns/{turn}/cancel"), json!({}))
            .await?;
    assert_eq!(reply.status, 202, "{}", reply.text);
    Ok(())
}

async fn ends_cancelled(s: &Scenario, turn: &str) -> Result<(), HarnessError> {
    let ended =
        s.gw.wait_terminal("general", turn, Duration::from_secs(30))
            .await?;
    assert_eq!(
        turn_state(&ended),
        "cancelled",
        "{ended}\n{}",
        s.agent.logs()
    );
    Ok(())
}

/// Stops the turn held at `held`'s point, and lets it go only once the stop has
/// cut it: the stop's own record is then at `stop_persist`.
async fn stop_while_held(
    s: &Scenario,
    barrier: &mut Barrier,
    turn: &str,
) -> Result<(), HarnessError> {
    let mut held = barrier.held().await;
    stop(s, turn).await?;
    let mut recording = barrier.held().await;
    held.write_all(b"1").await?;
    recording.write_all(b"1").await?;
    ends_cancelled(s, turn).await
}

/// CLA-24: a stop before a Butler command starts keeps it from running, and
/// what claude said ahead of the call is no answer.
#[tokio::test]
async fn cla_24_stop_before_the_tool_starts() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let said = format!("interim-{}", nonce());
    let script = json!([[
        { "say": said },
        command("echo ran > ran.txt"),
        { "say": "should-not-deliver" }
    ]]);
    let (mut barrier, address) = Barrier::start_all(vec!["tool_start", "stop_persist"]).await;
    let setup = setup("CLA-24", Access::FullAccess)?.env("BUTLER_TEST_PAUSE_ADDR", address);
    let (mut s, _) = start_claude(setup, script).await?;
    let turn = s.gw.say_turn("general", "Run it").await?;
    stop_while_held(&s, &mut barrier, &turn).await?;
    // A graceful restart waits out the cut run: what follows is what it left.
    s.restart().await?;
    assert!(!s.sandbox.chat_folder("general")?.join("ran.txt").exists());
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let calls = db
        .prepare("SELECT status FROM btcc_guided_tool_calls WHERE turn_id=?1")?
        .query_map([&turn], |row| row.get(0))?
        .collect::<Result<Vec<String>, _>>()?;
    assert_eq!(calls, ["cancelled"]);
    let messages = s.gw.messages("general").await?;
    assert!(!json!(messages).to_string().contains(&said), "{messages:?}");
    s.finish().await
}

/// A stop that arrives just ahead of the program's start: it never starts.
/// `external_started` is reached right after a start, so nothing may wait there.
async fn stop_before_the_start(setup: Setup) -> Result<(), HarnessError> {
    let points = vec!["external_start", "stop_persist", "external_started"];
    let (mut barrier, address) = Barrier::start_all(points).await;
    let mut s = setup.env("BUTLER_TEST_PAUSE_ADDR", address).start().await?;
    let turn = s.gw.say_turn("general", "Say done").await?;
    stop_while_held(&s, &mut barrier, &turn).await?;
    // A graceful restart waits out the agent's runs: nothing is still starting.
    s.restart().await?;
    barrier.assert_none_held();
    s.finish().await
}

/// CLA-25: no claude turn process is launched for a stopped turn.
#[tokio::test]
async fn cla_25_stop_before_claude_starts() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("CLA-25", Access::FullAccess)?.env(
        "BUTLER_CLAUDE_BIN",
        fixture_binary("fake_claude")?.to_string_lossy(),
    );
    stop_before_the_start(setup).await
}

/// EXT-07: nor an agy one.
#[tokio::test]
async fn ext_07_stop_before_agy_starts() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = Setup::new("EXT-07")?
        .access(Access::FullAccess)
        .without_credential()
        .model(ModelChoice {
            model: "agy/gemini-4-neon".into(),
            effort: Some("high".into()),
        })
        .env(
            "BUTLER_AGY_BIN",
            fixture_binary("fake_agy")?.to_string_lossy(),
        );
    stop_before_the_start(setup).await
}

/// CLA-26: a stopped turn keeps what claude had said and the user was reading.
#[tokio::test]
async fn cla_26_stopped_turn_keeps_its_text() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let said = format!("partial-{}", nonce());
    let setup = setup("CLA-26", Access::FullAccess)?;
    let never = setup.sandbox.home.join("never");
    let script = json!([[{ "say": said }, { "wait_for": never }]]);
    let (s, _) = start_claude(setup, script).await?;
    let live = LiveEvents::subscribe(&s.gw, 0).await?;
    let turn = s.gw.say_turn("general", "Start answering").await?;
    live.wait_for(Duration::from_secs(30), |event| {
        event["payload"]["event"]["payload"]["textDelta"] == said.as_str()
    })
    .await?;
    stop(&s, &turn).await?;
    ends_cancelled(&s, &turn).await?;
    let messages = s.gw.messages("general").await?;
    let kept = messages
        .iter()
        .find(|m| m["turn_id"] == turn && m["role"] == "assistant");
    assert!(
        kept.is_some_and(|m| m["text"] == said.as_str()),
        "{messages:?}"
    );
    s.finish().await
}
