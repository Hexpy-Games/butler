//! A Stop whose cancel record failed is sent again.

use std::path::PathBuf;

use super::*;

fn cancel_record(s: &Scenario) -> PathBuf {
    let records: Vec<_> = fs::read_dir(s.sandbox.data.join("runtime/inbound-events/pending"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            let record: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
            record
                .pointer("/envelope/control/kind")
                .and_then(Value::as_str)
                == Some("cancel_turn")
        })
        .collect();
    let [record] = records.as_slice() else {
        panic!("expected one pending cancel record: {records:?}");
    };
    record.clone()
}

#[tokio::test]
async fn stop_pressed_again_after_a_failed_cancel_ends_the_turn() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = Setup::new("STOP-PRESSED-AGAIN-AFTER-FAILED-CANCEL")?
        .cassette("TURN-01")
        .replay_only()
        .env("BUTLER_E2E_TIER", "stub")
        .env("BUTLER_E2E_HOLD_QUEUE_MESSAGE", HELD)
        .start()
        .await?;
    let turn = hold_unadmitted_stop(&mut s).await?;
    let path = cancel_record(&s);
    let mut record: Value = serde_json::from_slice(&fs::read(&path)?).unwrap();
    record["envelope"].as_object_mut().unwrap().remove("sender");
    fs::write(path, serde_json::to_vec(&record).unwrap())?;
    fs::write(
        s.sandbox.data.join("e2e-dispatch-ready-release"),
        b"release",
    )?;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let state = s.gw.turn("general", &turn).await?.unwrap();
        if state["cancellable"] == true {
            assert_eq!(turn_state(&state), "cancelling", "{state}");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Stop did not become cancellable: {state}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let cancel =
        s.gw.post(&format!("/turns/{turn}/cancel"), json!({}))
            .await?;
    assert_eq!(cancel.status, 202, "{}", cancel.text);
    let settled =
        s.gw.wait_terminal("general", &turn, Duration::from_secs(20))
            .await?;
    assert_eq!(turn_state(&settled), "cancelled", "{settled}");
    assert_settled(&s, &turn, true);
    assert_never_admitted(&s, &turn);
    assert_follow_up_paused(&s).await?;
    resume_and_deliver_follow_up(&s).await?;
    s.finish().await
}

#[tokio::test]
async fn restart_sends_a_failed_stop_again() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = Setup::new("RESTART-SENDS-FAILED-STOP-AGAIN")?
        .cassette("TURN-01")
        .replay_only()
        .env("BUTLER_E2E_TIER", "stub")
        .env("BUTLER_E2E_HOLD_QUEUE_MESSAGE", HELD)
        .start()
        .await?;
    let turn = hold_unadmitted_stop(&mut s).await?;
    s.agent.terminate().await?;
    let record = cancel_record(&s);
    let failed = s.sandbox.data.join("runtime/inbound-events/failed");
    fs::create_dir_all(&failed)?;
    fs::rename(&record, failed.join(record.file_name().unwrap()))?;
    s.agent.launch.remove_env("BUTLER_E2E_HOLD_DISPATCH_READY");
    s.gw = s.agent.start_again().await?;
    let settled =
        s.gw.wait_terminal("general", &turn, Duration::from_secs(20))
            .await?;
    assert_eq!(turn_state(&settled), "cancelled", "{settled}");
    assert_settled(&s, &turn, true);
    assert_never_admitted(&s, &turn);
    assert_follow_up_paused(&s).await?;
    resume_and_deliver_follow_up(&s).await?;
    s.finish().await
}
