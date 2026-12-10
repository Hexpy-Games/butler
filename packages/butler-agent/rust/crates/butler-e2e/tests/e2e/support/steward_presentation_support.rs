//! Set up steward scenarios and inspect delegated results.
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "E2E helpers shared by several test binaries; test assertions"
)]

use butler_e2e::e2e::{HarnessError, cassette::Cassette, scenario::Setup};
use serde_json::Value;
use std::time::{Duration, Instant};

pub(crate) async fn unfinished_disposition_recovers_in_child() -> Result<(), HarnessError> {
    use std::sync::atomic::Ordering;
    let (url, script, server) = crate::steward_presentation::stub::start().await?;
    script.open_disposition.store(true, Ordering::SeqCst);
    script.release.notify_one();
    let setup = setup("STEWARD-OPEN-DISPOSITION", &url)?;
    for name in ["a.txt", "b.txt"] {
        std::fs::write(setup.sandbox.data.join(name), name)?;
    }
    *script.workspace.lock().unwrap() = setup.sandbox.data.display().to_string();
    let s = setup.start().await?;
    s.turn("general", crate::steward_presentation::stub::OWNER)
        .await?;
    let deadline = Instant::now() + Duration::from_secs(30);
    let child = loop {
        let view = s.gw.get("/session-view?session_id=general").await?;
        let child = &view.data()["steward_children"][0];
        if child["result"].is_object() {
            break child.clone();
        }
        assert!(
            Instant::now() < deadline,
            "Open disposition lost its parent result: {view:?}\n{}",
            s.agent.logs()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(child["result"]["status"], "success", "{child}");
    let requests = script.requests.lock().unwrap().clone();
    let correction = requests
        .iter()
        .find(|r| r.to_string().contains("occurred 5 times"))
        .unwrap();
    assert!(correction.to_string().contains("Current Work:"));
    assert!(correction.to_string().contains("record_work_disposition"));
    assert!(
        requests
            .iter()
            .filter(|r| r.to_string().contains("Delegated result"))
            .all(|r| !r.to_string().contains("occurred 5 times")),
        "child counts leaked to parent"
    );
    assert_eq!(child["approved_plan_completed"], 2);
    loop {
        let messages = s.gw.messages("general").await?;
        if messages.iter().any(|message| {
            message["text"] == "Delegated work could not complete; progress remains saved."
        }) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Failed child result never reached the parent: {messages:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    s.finish().await?;
    server.abort();
    Ok(())
}
pub(crate) async fn wait_result(
    s: &butler_e2e::e2e::scenario::Scenario,
) -> Result<Value, HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let view = s.gw.get("/session-view?session_id=general").await?;
        let child = &view.data()["steward_children"][0];
        let messages = s.gw.messages("general").await?;
        if child["result"].is_object()
            && messages.iter().any(|message| {
                message["text"] == "Approach B verified." && message["status"] == "delivered"
            })
        {
            return Ok(child.clone());
        }
        assert!(Instant::now() < deadline, "{view:?}\n{}", s.agent.logs());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
pub(crate) fn setup(id: &str, url: &str) -> Result<Setup, HarnessError> {
    // Worker profile choices use the configured local gateway endpoint.
    let setup = if std::env::var_os("BUTLER_E2E_FAULT_BIN").is_some() {
        Setup::mutates_installation(id)?
    } else {
        Setup::new(id)?
    };
    // Holding/interruption fixtures need the debug-only tool hooks. The
    // original navigation/event budgets still apply to this slower binary.
    if let Some(binary) = std::env::var_os("BUTLER_E2E_FAULT_BIN") {
        butler_e2e::e2e::executable::copy(std::path::Path::new(&binary), &setup.sandbox.binary)?;
    }
    Ok(setup
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1")))
}
