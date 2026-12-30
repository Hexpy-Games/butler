use super::*;
use crate::manage_chats::access::unavailable;
use butler_e2e::e2e::gateway::turn_state;
#[path = "ordering.rs"]
mod ordering;
#[path = "pause.rs"]
mod pause;
#[tokio::test]
async fn ss2_schedule_origin_hides_the_prompt() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, _) = setup("SS2-REPORT", "2026-10-27T12:00:00.000Z").await?;
    create(&s, "general-report", "general", "2026-10-28T12:00:00.000Z").await?;
    let r =
        s.gw.post("/automations/general-report/run", json!({}))
            .await?;
    assert_eq!(r.status, 202, "{}", r.text);
    let message = report(&s, "general-report").await?;
    let turn = &message["turn_id"];
    assert_eq!(
        message["initiated"],
        json!({"kind":"schedule_report","quiet":false,"automation_id":"general-report","automation_title":"Daily report"})
    );
    assert!(
        !s.gw
            .messages("general")
            .await?
            .iter()
            .any(|m| m["turn_id"] == *turn && m["role"] == "user")
    );
    let navigation = s.gw.get("/navigation").await?;
    assert_eq!(
        navigation.data()["chats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == "general")
            .unwrap()["unread"],
        true
    );
    assert_eq!(
        s.gw.post("/sessions/general/read", json!({})).await?.data()["changed"],
        true
    );
    let navigation = s.gw.get("/navigation").await?;
    assert_eq!(
        navigation.data()["chats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == "general")
            .unwrap()["unread"],
        false
    );
    let events = s.gw.events_since(0).await?;
    assert!(!events.iter().any(|e| e["type"] == "message.created"
        && e["payload"]["message"]["turn_id"] == *turn
        && e["payload"]["message"]["role"] == "user"));
    assert!(events.iter().any(|e| (e["type"] == "message.created"
        || e["type"] == "message.updated")
        && e["payload"]["message"]["id"] == message["id"]
        && e["payload"]["message"]["initiated"]["kind"] == "schedule_report"));
    let session =
        s.gw.post("/sessions", json!({"kind":"chat","title":"Other"}))
            .await?;
    let chat = session.data()["session"]["id"].as_str().unwrap();
    create(&s, "other-report", chat, "2026-10-28T12:00:00.000Z").await?;
    let r =
        s.gw.post("/automations/other-report/run", json!({}))
            .await?;
    let turn = r.data()["run"]["turn_id"].as_str().unwrap();
    s.gw.wait_terminal(chat, turn, Duration::from_secs(90))
        .await?;
    assert!(
        !s.gw
            .messages(chat)
            .await?
            .iter()
            .any(|m| m["turn_id"] == turn && m["role"] == "user")
    );
    // The report keeps the name its schedule had when the run was sent.
    let renamed =
        s.gw.patch("/automations/general-report", json!({"title":"Renamed"}))
            .await?;
    assert_eq!(renamed.status, 200, "{}", renamed.text);
    let message = report(&s, "general-report").await?;
    assert_eq!(message["initiated"]["automation_title"], "Daily report");
    let deleted = s.gw.delete("/automations/general-report").await?;
    assert_eq!(deleted.status, 200, "{}", deleted.text);
    let message = report(&s, "general-report").await?;
    assert_eq!(message["initiated"]["automation_title"], "Daily report");
    rusqlite::Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?
        .execute("UPDATE app_automation_run_inputs SET title=NULL", [])?;
    let message = report(&s, "general-report").await?;
    assert_eq!(
        message["initiated"],
        json!({"kind":"schedule_report","quiet":false,"automation_id":"general-report"})
    );
    s.finish().await
}

#[tokio::test]
async fn quiet_hours_queue_then_release_without_a_new_request() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, address) = setup("SS2-QUIET", "2026-10-27T06:59:59.000Z").await?;
    create(&s, "quiet-report", "general", "2026-10-27T06:59:59.000Z").await?;
    let r = s.gw.post("/automations/dispatch-due", json!({})).await?;
    assert_eq!(r.status, 202, "{}", r.text);
    assert_eq!(runs(&s, "quiet-report").await?[0]["state"], "queued");
    assert_eq!(s.gw.messages("general").await?, [] as [Value; 0]);
    create(&s, "manual-report", "general", "2026-10-28T12:00:00.000Z").await?;
    s.gw.post("/sessions/general/composing", json!({})).await?;
    let manual =
        s.gw.post("/automations/manual-report/run", json!({}))
            .await?;
    assert_eq!(manual.data()["run"]["state"], "succeeded");
    let turn = manual.data()["run"]["turn_id"].as_str().unwrap();
    s.gw.wait_terminal("general", turn, Duration::from_secs(90))
        .await?;
    assert_eq!(runs(&s, "quiet-report").await?[0]["state"], "queued");
    // Let the enqueue notifications settle before changing the clock.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let start = Instant::now();
    clock(&address, "2026-10-27T07:00:10.000Z").await?;
    let message = report(&s, "quiet-report").await?;
    eprintln!("SS2 quiet_release_ms={}", start.elapsed().as_millis());
    assert_eq!(message["text"], "Complete scheduled report.");
    let records = runs(&s, "quiet-report").await?;
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["scheduled_at"], "2026-10-27T06:59:59.000Z");
    assert_eq!(records[0]["late"], false);
    s.finish().await
}

/// A retried report keeps its caption, also a retry of the retry.
#[tokio::test]
async fn ss2_a_retried_report_keeps_its_origin() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut s, _) = setup("SS2-RETRY", "2026-10-27T12:00:00.000Z").await?;
    create(&s, "general-report", "general", "2026-10-28T12:00:00.000Z").await?;
    edit(&s, json!({"access_mode":"auto"})).await?;
    s.provider()?.set_chat_responder(unavailable);
    let run =
        s.gw.post("/automations/general-report/run", json!({}))
            .await?;
    assert_eq!(run.status, 202, "{}", run.text);
    let turn = run.data()["run"]["turn_id"].as_str().unwrap().to_owned();
    s.gw.wait_terminal("general", &turn, Duration::from_secs(90))
        .await?;
    let failed = reply_of(&s, &turn).await?;
    assert_eq!(failed["status"], "failed", "{failed}");
    let origin = origin_of(&failed);
    assert_eq!(origin["kind"], "schedule_report", "{failed}");
    assert!(failed.get("retries_turn_id").is_none(), "{failed}");
    // The chat allows everything here; the retry keeps to what its schedule allows.
    let again = retried(&s, &turn).await?;
    let reply = reply_of(&s, &again).await?;
    assert_eq!(origin_of(&reply), origin);
    assert_eq!(reply["retries_turn_id"], turn.as_str(), "{reply}");
    assert_eq!(reply_of(&s, &turn).await?["retryable"], false);
    let controls = &s.gw.turn("general", &again).await?.unwrap()["execution_controls"];
    assert_eq!(controls["access_mode"], "auto", "{controls}");
    assert_eq!(
        controls["schedule_run"]["automation_id"], "general-report",
        "{controls}"
    );
    // Now the chat allows less than the schedule.
    let narrowed =
        s.gw.patch(
            "/sessions/general/controls",
            json!({"access_mode":"read_only"}),
        )
        .await?;
    assert_eq!(narrowed.status, 200, "{}", narrowed.text);
    s.provider()?
        .set_chat_responder(|_| Some(butler_e2e::e2e::provider::title_response("Retried.")));
    let last = retried(&s, &again).await?;
    let reply = reply_of(&s, &last).await?;
    assert_eq!(reply["status"], "delivered", "{reply}");
    assert_eq!(origin_of(&reply), origin);
    assert_eq!(reply["retries_turn_id"], again.as_str(), "{reply}");
    let events = s.gw.events_since(0).await?;
    assert!(
        events.iter().any(|e| {
            let message = &e["payload"]["message"];
            (e["type"] == "message.created" || e["type"] == "message.updated")
                && message["id"] == reply["id"]
                && message["initiated"]["kind"] == "schedule_report"
                && message["retries_turn_id"] == again.as_str()
        }),
        "{events:?}"
    );
    let controls = &s.gw.turn("general", &last).await?.unwrap()["execution_controls"];
    assert_eq!(controls["access_mode"], "read_only", "{controls}");
    assert_eq!(
        controls["schedule_run"]["automation_id"], "general-report",
        "{controls}"
    );
    s.restart().await?;
    assert_eq!(origin_of(&reply_of(&s, &last).await?), origin);
    s.finish().await
}

/// The schedule was lowered after its unattended run failed: the retry runs under the lower permission, and the person who asked for it can answer the card.
#[tokio::test]
async fn ss2_a_retried_report_follows_its_schedules_permission() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, address) = setup("SS2-RETRY-ACCESS", "2026-10-27T12:00:00.000Z").await?;
    create(&s, "general-report", "general", "2026-10-27T12:01:00.000Z").await?;
    let spec = json!({"id":"write","name":"write_file","arguments":{"path":"report.txt","content":"ready"}});
    edit(
        &s,
        json!({"access_mode":"full_access","browser_signin":true,"browser_payment":true,"prompt_body":format!("fixture-call:{spec}")}),
    )
    .await?;
    s.provider()?.set_chat_responder(unavailable);
    clock(&address, "2026-10-27T12:01:00.000Z").await?;
    let due = s.gw.post("/automations/dispatch-due", json!({})).await?;
    assert_eq!(due.status, 202, "{}", due.text);
    let deadline = Instant::now() + Duration::from_secs(30);
    let turn = loop {
        let runs = runs(&s, "general-report").await?;
        if let Some(turn) = runs.first().and_then(|run| run["turn_id"].as_str()) {
            break turn.to_owned();
        }
        assert!(Instant::now() < deadline, "{runs:?}");
        tokio::time::sleep(Duration::from_millis(25)).await;
    };
    s.gw.wait_terminal("general", &turn, Duration::from_secs(90))
        .await?;
    let controls = &s.gw.turn("general", &turn).await?.unwrap()["execution_controls"];
    assert_eq!(controls["schedule_run"]["unattended"], true, "{controls}");
    edit(
        &s,
        json!({"access_mode":"ask_first","browser_signin":false}),
    )
    .await?;
    s.provider()?
        .set_chat_responder(crate::manage_chats::stub::respond);
    let retry =
        s.gw.post(&format!("/turns/{turn}/retry-current"), json!({}))
            .await?;
    assert_eq!(retry.status, 202, "{}", retry.text);
    let fresh = retry.data()["turn"]["id"].as_str().unwrap().to_owned();
    let paused =
        s.gw.wait_turn(
            "general",
            &fresh,
            &["waiting_for_form", "failed", "delivered"],
            Duration::from_secs(30),
        )
        .await?;
    assert_eq!(turn_state(&paused), "waiting_for_form", "{paused}");
    let controls = &paused["execution_controls"];
    assert_eq!(controls["access_mode"], "ask_first", "{controls}");
    assert_eq!(controls["schedule_run"]["unattended"], false, "{controls}");
    assert_eq!(
        controls["schedule_run"]["browser"],
        json!({"signin":false,"payment":true}),
        "{controls}"
    );
    let file = s.sandbox.chat_folder("general")?.join("report.txt");
    assert!(!file.exists());
    crate::access_tiers::authority::approve(&s, "general", "allow", None).await?;
    s.gw.wait_terminal("general", &fresh, Duration::from_secs(90))
        .await?;
    assert!(file.exists());
    s.finish().await
}

/// The reply's origin without `quiet`, which is each reply's own.
fn origin_of(reply: &Value) -> Value {
    let mut origin = reply["initiated"].clone();
    if let Some(fields) = origin.as_object_mut() {
        fields.remove("quiet");
    }
    origin
}

async fn reply_of(s: &Scenario, turn: &str) -> Result<Value, HarnessError> {
    let messages = s.gw.messages("general").await?;
    Ok(messages
        .iter()
        .find(|m| m["role"] == "assistant" && m["turn_id"] == turn)
        .unwrap_or_else(|| panic!("no reply for {turn}: {messages:?}"))
        .clone())
}

async fn edit(s: &Scenario, change: Value) -> Result<(), HarnessError> {
    let reply = s.gw.patch("/automations/general-report", change).await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    Ok(())
}

/// Retries the failed `turn` and returns the fresh turn once it ends.
async fn retried(s: &Scenario, turn: &str) -> Result<String, HarnessError> {
    let reply =
        s.gw.post(&format!("/turns/{turn}/retry-current"), json!({}))
            .await?;
    assert_eq!(reply.status, 202, "{}", reply.text);
    let fresh = reply.data()["turn"]["id"].as_str().unwrap().to_owned();
    s.gw.wait_terminal("general", &fresh, Duration::from_secs(90))
        .await?;
    Ok(fresh)
}
