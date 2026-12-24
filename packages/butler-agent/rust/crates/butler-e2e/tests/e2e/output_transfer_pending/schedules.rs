use super::*;
use std::time::Duration;

const DUE: &str = "2026-10-27T11:00:00.000Z";
const FUTURE: &str = "2099-01-01T00:00:00.000Z";

async fn runs(s: &Scenario) -> Result<Vec<serde_json::Value>, HarnessError> {
    let r = s.gw.get("/automations/held/runs").await?;
    assert_eq!(r.status, 200, "{r:?}");
    Ok(r.data()["runs"].as_array().unwrap().clone())
}
async fn dispatch(s: &Scenario) -> Result<(), HarnessError> {
    let r = s.gw.post("/automations/dispatch-due", json!({})).await?;
    assert_eq!(r.status, 202, "{r:?}");
    Ok(())
}
async fn create(s: &Scenario, target: &str, kind: &str) -> Result<(), HarnessError> {
    let r =
        s.gw.post(
            "/automations",
            json!({
                "id":"held", "title":"Held schedule", "prompt_body":"Prepare a report.",
                "target_session_id":target, "schedule_type":kind, "interval_seconds":86400,
                "start_at":FUTURE, "run_at":FUTURE
            }),
        )
        .await?;
    assert_eq!(r.status, 201, "{r:?}");
    Ok(())
}
async fn start() -> Result<Scenario, HarnessError> {
    let setup = setup("TRANSFER-SCHEDULE")?.clock_after_daily_jobs("2026-10-27T12:00:00.000Z")?;
    schema(&setup.sandbox.data, true)?;
    let s = setup.start().await?;
    s.provider()?.set_chat_responder(|_| {
        Some(butler_e2e::e2e::provider::title_response(
            "Complete scheduled report.",
        ))
    });
    Ok(s)
}
fn make_overdue(s: &Scenario) -> Result<(), HarnessError> {
    app(s)?.execute(
        "UPDATE app_automations SET start_at=?1,run_at=?1,next_run_at=?1 WHERE id='held'",
        [DUE],
    )?;
    Ok(())
}
async fn overdue(s: &mut Scenario) -> Result<(), HarnessError> {
    s.agent.terminate().await?;
    make_overdue(s)?;
    s.gw = s.agent.start_again().await?;
    Ok(())
}
async fn assert_once(s: &Scenario, chat: &str) -> Result<serde_json::Value, HarnessError> {
    // Observe only: a missing wake must not be rescued by dispatch-due.
    let record = tokio::time::timeout(Duration::from_secs(90), async {
        loop {
            let records = runs(s).await?;
            assert!(records.len() <= 1, "duplicate runs: {records:?}");
            if let Some(record) = records.first() {
                assert_ne!(record["state"], "failed", "{record}");
                if record["state"] == "succeeded" {
                    return Ok::<_, HarnessError>(record.clone());
                }
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .map_err(|_| HarnessError("the due schedule did not run".into()))??;
    let turn_id = record["turn_id"].as_str().unwrap();
    let turn =
        s.gw.wait_terminal(chat, turn_id, Duration::from_secs(90))
            .await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    let messages = s.gw.messages(chat).await?;
    let replies: Vec<_> = messages
        .iter()
        .filter(|m| m["role"] == "assistant" && m["turn_id"] == turn_id)
        .collect();
    assert_eq!(replies.len(), 1, "{messages:?}");
    assert_eq!(replies[0]["text"], "Complete scheduled report.");
    dispatch(s).await?;
    assert_eq!(runs(s).await?.len(), 1);
    assert_eq!(s.gw.turns(chat).await?.len(), 1);
    Ok(record)
}
#[tokio::test]
async fn due_schedule_runs_after_a_clear_with_an_unreadable_output() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = start().await?;
    let (_, _, _obstacle, _) = blocked(&mut s).await?;
    create(&s, "general", "once").await?;
    overdue(&mut s).await?;
    assert_once(&s, "general").await?;
    s.finish().await
}

#[tokio::test]
async fn due_schedule_waits_while_its_chat_is_relocating() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = start().await?;
    let target = chat(&s).await?;
    create(&s, &target, "once").await?;
    s.agent.terminate().await?;
    make_overdue(&s)?;
    app(&s)?.execute(
        "INSERT INTO app_session_context_gate VALUES(?1,'relocate','relocation')",
        [&target],
    )?;
    s.gw = s.agent.start_again().await?;
    dispatch(&s).await?;
    assert_eq!(runs(&s).await?, [] as [serde_json::Value; 0]);
    let held = s.gw.get("/automations/held").await?;
    assert_eq!(held.data()["automation"]["next_run_at"], DUE, "{held:?}");
    s.agent.terminate().await?;
    app(&s)?.execute("DELETE FROM app_session_context_gate", [])?;
    s.gw = s.agent.start_again().await?;
    assert_once(&s, &target).await?;
    s.finish().await
}
