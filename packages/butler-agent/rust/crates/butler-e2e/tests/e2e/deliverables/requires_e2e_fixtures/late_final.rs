use super::*;
use rusqlite::{OptionalExtension, params};

#[tokio::test]
async fn stopped_turn_shows_its_late_reply() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    late_final_reaches_the_user(true).await
}

#[tokio::test]
async fn turn_ended_by_an_older_build_shows_its_late_reply() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    late_final_reaches_the_user(false).await
}

async fn late_final_reaches_the_user(stopped: bool) -> Result<(), HarnessError> {
    let (mut barrier, address) = DeliveryBarrier::start().await?;
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("DELIVERABLE-LATE-FINAL")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .env("BUTLER_TEST_PAUSE_ADDR", address);
    let prompt = "Answer the first question.";
    *script.prompt.lock().unwrap() = prompt.into();
    let mut answer = done();
    answer["content"][0]["text"] = json!("The whole answer of A.");
    *script.steps.lock().unwrap() = [answer].into();

    let mut s = setup.start().await?;
    let a = s.gw.say_turn("general", prompt).await?;
    let mut held = barrier.held().await;
    let app = app_db(&s)?;
    let mut writer = sqlite::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
    writer.busy_timeout(Duration::from_secs(5))?;
    let timeout = Duration::from_secs(30);
    if stopped {
        let cancel = s.gw.post(&format!("/turns/{a}/cancel"), json!({})).await?;
        assert_eq!(cancel.status, 202, "{}", cancel.text);
        poll(timeout, || {
            app.query_row(
                "SELECT state FROM app_turn_cancel_outbox WHERE turn_id=?1",
                [&a],
                |row| row.get::<_, String>(0),
            )
            .ok()
            .filter(|state| matches!(state.as_str(), "accepted" | "completed"))
        })
        .await
        .expect("Stop acknowledgement");
    } else {
        let tx = writer.transaction()?;
        assert_eq!(tx.execute(
            "UPDATE turns SET state='cancelled',safe_status_label='Cancelled',safe_error_code='turn_cancelled',retryable=0,cancellable=0 WHERE id=?1",
            [&a],
        )?, 1);
        assert_eq!(tx.execute(
            "UPDATE session_queued_messages SET state='failed',safe_error_code='turn_cancelled',claim_id=NULL,claim_owner=NULL,claimed_at=NULL,lease_expires_at=NULL WHERE chat_id='general' AND turn_id=?1",
            [&a],
        )?, 1);
        tx.commit()?;
    }

    writer.execute_batch("BEGIN IMMEDIATE")?;
    held.write_all(b"1").await?;
    let processed = s.sandbox.data.join("runtime/inbound-events/processed");
    poll(Duration::from_secs(4), || {
        let Ok(entries) = std::fs::read_dir(&processed) else {
            return None;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.extension().and_then(std::ffi::OsStr::to_str) != Some("json") {
                continue;
            }
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            let record: Value = serde_json::from_slice(&bytes).unwrap();
            if record["envelope"]["routingHints"]["turnId"] == a
                && record["envelope"]["control"].is_null()
            {
                return Some(());
            }
        }
        None
    })
    .await
    .unwrap_or_else(|| panic!("final dispatch did not settle\n{}", s.agent.logs()));
    writer.execute_batch("ROLLBACK")?;
    drop(writer);

    let transcript = s.sandbox.data.join("transcripts/butler_app-general.jsonl");
    let projected = |db: &Connection, b: Option<&str>| -> Option<()> {
        let answer = |turn: &str, text: &str| {
            db.query_row(
                "SELECT count(*)=1 AND sum(status='delivered' AND text=?2)=1 FROM messages WHERE turn_id=?1 AND role='assistant'",
                params![turn, text],
                |row| row.get::<_, Option<bool>>(0),
            )
            .unwrap()
            .unwrap_or(false)
        };
        let delivered = db
            .query_row(
                "SELECT state='delivered' FROM turns WHERE id=?1 AND chat_id='general'",
                [&a],
                |row| row.get::<_, bool>(0),
            )
            .unwrap();
        let bytes = db.query_row(
            "SELECT projected_bytes FROM app_transcript_projection_checkpoints WHERE chat_id='general'",
            [],
            |row| row.get::<_, u64>(0),
        ).optional().unwrap();
        (delivered
            && answer(&a, "The whole answer of A.")
            && b.is_none_or(|turn| answer(turn, "Done."))
            && bytes == Some(std::fs::metadata(&transcript).unwrap().len()))
        .then_some(())
    };
    poll(timeout, || projected(&app, None))
        .await
        .expect("A and projection cursor");

    let client = format!("client-{}", uuid::Uuid::new_v4());
    let sent = s.gw.post("/messages",
        json!({"chat_id":"general","text":"Answer the next question.","client_message_id":client}),
    ).await?;
    assert_eq!(sent.status, 202, "{}", sent.text);
    let b = poll(timeout, || {
        let b = app.query_row(
            "SELECT b.id FROM session_queued_messages q JOIN turns b ON b.id=q.turn_id JOIN turns a ON a.id=?1 WHERE q.chat_id='general' AND q.client_message_id=?2 AND b.rowid>a.rowid AND b.state='delivered'",
            params![a, client],
            |row| row.get::<_, String>(0),
        ).optional().unwrap()?;
        projected(&app, Some(&b)).map(|()| b)
    }).await.expect("A, B and projection cursor");

    drop(app);
    s.restart().await?;
    let app = app_db(&s)?;
    poll(timeout, || projected(&app, Some(&b)))
        .await
        .expect("A, B and projection cursor after restart");
    drop(app);
    s.finish().await?;
    server.abort();
    Ok(())
}
