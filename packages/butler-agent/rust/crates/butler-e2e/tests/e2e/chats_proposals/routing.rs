use super::*;
use butler_e2e::e2e::{cassette::Cassette, scenario::Setup};

const TOPIC: &str = "Weekly report";

#[tokio::test]
async fn accept_new_chat_starts_conversation_and_updates_proposal() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = Setup::new("PROPOSAL-NEW-CHAT")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .clock_after_daily_jobs("2026-10-27T12:00:00Z")?;
    seed(&setup.sandbox.data, &json!({"to":"new_chat"}))?;
    let s = setup.start().await?;
    let row = proposal(&s).await?;
    let accepted =
        s.gw.post(
            "/memory/pattern-proposals/bundle-report",
            json!({"pattern_id":"check_in_report","decision":"accepted","expected_revision":1}),
        )
        .await?;
    assert_eq!(accepted.status, 200, "{}", accepted.text);
    let data = accepted.data();
    let chat = data["conversation"]["session_id"].as_str().unwrap();
    let sessions = s.gw.get("/sessions").await?;
    assert!(
        sessions.data()["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|session| session["id"] == chat && session["title"] == TOPIC)
    );
    let posted = tokio::time::timeout(Duration::from_secs(90), async {
        loop {
            let rows = s.gw.messages(chat).await?;
            if !rows.is_empty() {
                return Ok::<_, HarnessError>(rows);
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("first conversation message")?;
    assert_eq!(posted.len(), 1);
    assert_eq!(posted[0]["role"], "assistant");
    assert_eq!(
        posted[0]["text"],
        row["initiated"]["panel"]["candidates"][0]["body"]
    );
    let updated = proposal(&s).await?;
    assert_eq!(updated["text"], format!("Started in ‘{TOPIC}’."));
    assert_eq!(
        updated["initiated"]["panel"]["candidates"][0]["conversation"],
        json!({"session_id":chat,"title":TOPIC})
    );
    let events = s.gw.events_since(0).await?;
    assert_eq!(
        events
            .iter()
            .filter(|event| event["type"] == "message.updated"
                && event["payload"]["message"]["id"] == row["id"])
            .count(),
        1
    );
    s.finish().await
}

#[tokio::test]
async fn accept_existing_chat_posts_without_creating_session() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = Setup::new("PROPOSAL-EXISTING-CHAT")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .clock_after_daily_jobs("2026-10-27T12:00:00Z")?
        .start()
        .await?;
    let created =
        s.gw.post("/sessions", json!({"kind":"chat","title":"Reports"}))
            .await?;
    let created = created.data();
    let chat = created["session"]["id"].as_str().unwrap();
    let before = s.gw.get("/sessions").await?.data()["sessions"]
        .as_array()
        .unwrap()
        .len();
    seed(&s.sandbox.data, &json!({"to":"chat","id":chat}))?;
    s.restart().await?;
    proposal(&s).await?;
    let accepted =
        s.gw.post(
            "/memory/pattern-proposals/bundle-report",
            json!({"pattern_id":"check_in_report","decision":"accepted","expected_revision":1}),
        )
        .await?;
    assert_eq!(accepted.status, 200, "{}", accepted.text);
    let posted = tokio::time::timeout(Duration::from_secs(90), async {
        loop {
            let rows = s.gw.messages(chat).await?;
            if !rows.is_empty() {
                return Ok::<_, HarnessError>(rows);
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("message in existing conversation")?;
    assert_eq!(posted[0]["text"], MESSAGE);
    assert_eq!(
        s.gw.get("/sessions").await?.data()["sessions"]
            .as_array()
            .unwrap()
            .len(),
        before
    );
    s.finish().await
}

#[tokio::test]
async fn mute_and_unmute_topic_check_revision() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = Setup::new("PROPOSAL-MUTE")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .clock_after_daily_jobs("2026-10-27T12:00:00Z")?;
    seed(&setup.sandbox.data, &json!({"to":"here"}))?;
    let s = setup.start().await?;
    proposal(&s).await?;
    let muted =
        s.gw.post(
            "/memory/pattern-proposals/bundle-report",
            json!({"pattern_id":"check_in_report","decision":"muted","expected_revision":1}),
        )
        .await?;
    assert_eq!(muted.status, 200, "{}", muted.text);
    assert_eq!(
        proposal(&s).await?["initiated"]["panel"]["candidates"][0]["state"],
        "muted"
    );
    let view = s.gw.get("/memory/patterns").await?;
    let view = view.data();
    assert_eq!(view["muted_topics"], json!([TOPIC]));
    let path = "/memory/pattern-topics/unmute";
    let unmuted =
        s.gw.post(
            path,
            json!({"topic":TOPIC,"expected_revision":view["revision"]}),
        )
        .await?;
    assert_eq!(unmuted.status, 200, "{}", unmuted.text);
    assert_eq!(
        s.gw.get("/memory/patterns").await?.data()["muted_topics"],
        json!([])
    );
    let stale =
        s.gw.post(
            path,
            json!({"topic":TOPIC,"expected_revision":view["revision"]}),
        )
        .await?;
    assert_eq!(stale.status, 409, "{}", stale.text);
    s.finish().await
}

fn seed(data: &std::path::Path, route: &Value) -> Result<(), HarnessError> {
    let store = json!({"schema":"butler.cognition.patterns.v1","revision":1,"patterns":[],"removed":[],
        "bundles":[{"id":"bundle-report","run_id":"report","level":"often","created_at":"2026-10-27T12:00:00Z",
            "candidates":[{"pattern_id":"check_in_report","state":"pending","title":"Report","topic":TOPIC,
                "route":route,"message":MESSAGE,"action":{"kind":"check_in","title":"Check in","prompt":"","deliver_to":"chats"}}]}]});
    let path = data.join("cognition/patterns");
    std::fs::create_dir_all(&path)?;
    std::fs::write(path.join("patterns.json"), serde_json::to_vec(&store)?)?;
    Ok(())
}
