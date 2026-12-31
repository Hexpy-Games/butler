use super::*;

#[tokio::test]
async fn conversation_list_status_carries_language_key() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("ASK-USER-STATUS-KEY")?
        .stub_cassette(stub::cassette()?)
        .start()
        .await?;
    let gate = s.provider()?.hold_turn_reply(stub::PROMPT);
    let turn = s.gw.say_turn("general", stub::PROMPT).await?;
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        let nav = s.gw.get("/navigation").await?;
        let general = nav.data()["chats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == "general")
            .unwrap();
        if general["safe_status_label_key"] == "generating" {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "generating status missing: {general}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    gate.release();
    let q = pending(&s, &turn, stub::questions()).await?;
    let nav = s.gw.get("/navigation").await?;
    let general = nav.data()["chats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["id"] == "general")
        .unwrap();
    assert_eq!(general["active_turn_state"], "waiting_for_form");
    assert_eq!(general["safe_status_label_key"], "waiting_for_form");
    assert!(general.get("safe_status_label_parameters").is_none());
    assert!(general.get("safe_status_content").is_none());
    reply(&s, &q, answer()).await?;
    completed(&s, &turn).await?;
    s.finish().await
}
