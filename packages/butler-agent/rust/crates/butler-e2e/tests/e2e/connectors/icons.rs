use super::*;
use butler_e2e::e2e::{cassette::ResponseRecord, fake_servers::FakeServer};

fn delivered(_: &Value) -> Option<ResponseRecord> {
    Some(stub::response(
        &json!({"type":"message","id":"connector_answer","role":"assistant","status":"completed",
            "content":[{"type":"output_text","text":"[delivered](https://delivered.invalid/)","annotations":[]}]}),
    ))
}

fn asked(_: &Value) -> Option<ResponseRecord> {
    Some(stub::response(
        &json!({"type":"message","id":"connector_answer","role":"assistant","status":"completed",
            "content":[{"type":"output_text","text":"[asked](https://asked.invalid/) [delivered](https://delivered.invalid/)","annotations":[]}]}),
    ))
}

#[tokio::test]
async fn icons_of_new_sites_follow_the_turn_that_wrote_them() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let site = FakeServer::favicons().await?;
    let setup = setup("CONNECTOR-ICONS")?.env("BUTLER_E2E_FAVICON_ORIGIN", &site.base_url);
    let root = package(&setup.sandbox.home, false)?;
    let s = setup.start().await?;
    install(&s, &root).await?;
    s.provider()?.set_chat_responder(delivered);
    let id = connect(&s, "batch", 0.025).await?;
    account(&s, &id, "connected").await?;
    emit(&s, &id, vec![event("untriaged")]).await?;
    count(
        &s,
        "SELECT count(*) FROM turns t JOIN messages m ON m.chat_id=t.chat_id AND m.turn_id=t.id
         WHERE t.state='delivered' AND m.role='assistant' AND instr(m.text,'https://delivered.invalid/')",
        1,
    )
    .await?;
    let turns = s.gw.turns("general").await?;
    let delivery = turns[0]["id"].as_str().unwrap();
    let icon = |host: &str, turn: Option<&str>| {
        let request =
            s.gw.http()
                .get(format!("{}/favicons", s.gw.base))
                .query(&[("host", host)])
                .header(
                    "user-agent",
                    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) \
                 Chrome/152.0.0.0 Safari/537.36 Butler/0",
                )
                .bearer_auth(&s.gw.token);
        match turn {
            Some(turn) => request.query(&[("turn", turn)]),
            None => request,
        }
        .send()
    };
    assert_eq!(
        icon("delivered.invalid", Some(delivery)).await?.status(),
        404
    );
    assert_eq!(icon("delivered.invalid", None).await?.status(), 404);
    assert_eq!(
        icon("delivered.invalid", Some("unknown")).await?.status(),
        404
    );
    assert!(site.seen().is_empty());

    s.provider()?.set_chat_responder(asked);
    let (user_turn, _) = s.turn("general", "Which sites?").await?;
    assert_eq!(
        icon("unnamed.invalid", Some(&user_turn)).await?.status(),
        404
    );
    assert!(site.seen().is_empty());
    assert_eq!(icon("asked.invalid", Some(&user_turn)).await?.status(), 200);
    let seen = site.seen().len();
    assert!(seen > 0);
    assert_eq!(icon("asked.invalid", Some(delivery)).await?.status(), 200);
    assert_eq!(site.seen().len(), seen);
    assert_eq!(
        icon("delivered.invalid", Some(&user_turn)).await?.status(),
        200
    );

    let saved = api(
        &s,
        Method::POST,
        "/internal/browser-host/visits",
        Some(json!({"visits":[{"url":"https://visited.invalid/page","title":"Visited",
            "favicon":"https://visited.invalid/icon.png","visitedAt":chrono::Utc::now().to_rfc3339(),
            "transition":"link","tabKind":"mine","butlerDriven":false,"source":"butler"}]})),
    )
    .await?;
    assert_eq!(saved.status, 200, "{}", saved.text);
    assert_eq!(icon("visited.invalid", None).await?.status(), 200);
    let seen = site.seen().len();
    assert_eq!(icon("sub.visited.invalid", None).await?.status(), 404);
    assert_eq!(site.seen().len(), seen);
    let saved =
        s.gw.post(
            "/library",
            json!({"id":"saved","kind":"bookmark","url":"https://saved.invalid/page",
            "title":"Saved","capturedAt":chrono::Utc::now().to_rfc3339()}),
        )
        .await?;
    assert_eq!(saved.status, 200, "{}", saved.text);
    assert_eq!(icon("saved.invalid", None).await?.status(), 200);
    s.finish().await
}
