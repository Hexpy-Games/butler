//! Send now at the commit point keeps the committed reply and runs the follow-up.
use super::*;

#[tokio::test]
async fn send_now_at_commit_keeps_the_reply_and_runs_the_follow_up() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server, first, chat) = crate::canon_link::setup_env(
        "STOP-ORIGIN-SEND-NOW-COMMIT",
        false,
        false,
        None,
        Some(("BUTLER_E2E_HOLD_DELIVERY", "before".into())),
    )
    .await?;
    script.release();
    let turn = s.gw.say_turn(&chat, QUESTION).await?;
    let held = s.sandbox.data.join("e2e-delivery-held");
    let deadline = Instant::now() + Duration::from_secs(30);
    while std::fs::read_to_string(&held).ok().as_deref() != Some(turn.as_str()) {
        assert!(
            Instant::now() < deadline,
            "delivery barrier was not reached"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let r =
        s.gw.post(
            &format!("/sessions/{chat}/canon/queue"),
            json!({"op":"start_now","epic_id":first}),
        )
        .await?;
    assert_eq!(r.status, 200, "{}", r.text);
    let db = Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
    let (step, _) = wait_row(&db, &chat, "text LIKE 'canon:epic/%'").await?;
    script.calls.lock().unwrap().insert(F1.into(), Vec::new());
    let r =
        s.gw.post("/session-queue", json!({"chat_id":chat,"text":F1}))
            .await?;
    assert_eq!(r.status, 202, "{}", r.text);
    let id = r.data()["queued_messages"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let r =
        s.gw.post(&format!("/session-queue/{id}/send-now"), json!({}))
            .await?;
    assert_eq!(r.status, 200, "{}", r.text);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let state: Option<String> = db
            .query_row(
                "SELECT state FROM app_turn_cancel_outbox WHERE turn_id=?1",
                [&turn],
                |r| r.get(0),
            )
            .optional()?;
        if matches!(state.as_deref(), Some("accepted" | "completed")) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "send now did not cancel: {state:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    std::fs::write(s.sandbox.data.join("e2e-delivery-release"), b"1")?;
    let ended =
        s.gw.wait_terminal(&chat, &turn, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&ended), "delivered", "{ended}");
    let messages = s.gw.messages(&chat).await?;
    let answers: Vec<_> = messages
        .iter()
        .filter(|m| m["turn_id"] == turn.as_str() && m["role"] == "assistant")
        .collect();
    assert_eq!(answers.len(), 1, "{messages:?}");
    assert_eq!(answers[0]["status"], "delivered");
    assert!(
        !answers[0]["text"].as_str().unwrap_or_default().is_empty(),
        "{}",
        answers[0]
    );
    let (_, follow_up) =
        wait_row(&db, &chat, &format!("id='{id}' AND turn_id IS NOT NULL")).await?;
    let (_, step_turn) =
        wait_row(&db, &chat, &format!("id='{step}' AND turn_id IS NOT NULL")).await?;
    let (follow_up, step_turn) = (follow_up.unwrap(), step_turn.unwrap());
    for sent in [&follow_up, &step_turn] {
        let terminal =
            s.gw.wait_terminal(&chat, sent, Duration::from_secs(30))
                .await?;
        assert_eq!(turn_state(&terminal), "delivered", "{terminal}");
    }
    s.finish().await?;
    server.abort();
    Ok(())
}
