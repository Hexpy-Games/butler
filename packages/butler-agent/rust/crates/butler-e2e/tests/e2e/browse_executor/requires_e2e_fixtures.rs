//! A stop accepted while a nested browser step is held: the step never starts.

use super::*;
use crate::stop_barrier::Barrier;
use std::sync::atomic::Ordering;
use tokio::io::AsyncWriteExt;

#[tokio::test]
async fn a_stop_keeps_a_nested_browser_step_from_starting() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let act = json!({"notes":"","next":{"act":{"steps":[{"action":"click","ref":"f0-e90"}]}}});
    let (mut barrier, address) = Barrier::start_all(vec!["tool_start", "stop_persist"]).await;
    let mut s = Setup::new("BROWSE-STOP")?
        .stub_cassette(recovery::cassette(
            "https://store.example/product-b",
            &[act.to_string()],
        )?)
        .env("BUTLER_TEST_PAUSE_ADDR", address)
        .start()
        .await?;
    let reply =
        s.gw.patch("/settings", json!({"browser":{"browsing_agent":"auto"}}))
            .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    let (host, actions) = host::start(&s).await?;
    let turn = s.gw.say_turn("general", "Recover page task").await?;
    // `browse` itself, then its open and observe steps.
    for _ in 0..3 {
        barrier.held().await.write_all(b"1").await?;
    }
    let mut act_step = barrier.held().await;
    let reply =
        s.gw.post(&format!("/turns/{turn}/cancel"), json!({}))
            .await?;
    assert_eq!(reply.status, 202, "{}", reply.text);
    let mut recording = barrier.held().await;
    act_step.write_all(b"1").await?;
    recording.write_all(b"1").await?;
    let ended =
        s.gw.wait_terminal("general", &turn, Duration::from_secs(30))
            .await?;
    assert_eq!(ended["state"], "cancelled", "{ended}");
    // A graceful restart waits out the cut run: what follows is what it left.
    // Nothing at startup closes a `started` row, so a wrong one stays visible.
    s.restart().await?;
    barrier.assert_none_held();
    assert_eq!(actions.load(Ordering::SeqCst), 0, "the page was acted on");
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let steps = db
        .prepare(
            "SELECT tool_name,status,coalesce(external_content,0) FROM btcc_guided_tool_calls
             WHERE turn_id=?1 ORDER BY rowid",
        )?
        .query_map([&turn], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<Result<Vec<(String, String, bool)>, _>>()?;
    let step = |name: &str, status: &str, external| (name.into(), status.into(), external);
    assert_eq!(
        steps,
        [
            // The `browse` call itself ends as the step it was cut at.
            step("browse", "cancelled", false),
            step("browser_open", "completed", true),
            step("browser_observe", "completed", true),
            step("browser_act", "cancelled", false),
        ]
    );
    host.abort();
    let _ = host.await;
    s.finish().await
}
