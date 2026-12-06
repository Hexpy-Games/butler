use super::{items, visit};
use butler_e2e::e2e::{
    HarnessError, gateway::turn_state, provider::Script, scenario::Setup, security::AdminClient,
};
use reqwest::Method;
use serde_json::json;

#[tokio::test]
async fn found_pages_from_answers_and_butler_visits() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let cited = "https://example.com/guide";
    let reference = "https://example.com/reference";
    let mut s = Setup::new("BROWSER-HISTORY-FOUND")?
        .synthetic(Script {
            rounds: 0,
            path_for: Box::new(|_| "unused".into()),
            final_text: format!(
                "Read the **[guide]({cited})** first. Next, try the [reference]({reference})."
            ),
        })
        .start()
        .await?;
    let session =
        s.gw.post("/sessions", json!({"kind":"chat","title":"Research"}))
            .await?;
    assert_eq!(session.status, 201, "{}", session.text);
    let chat = session.data()["session"]["id"].as_str().unwrap();
    let (_, turn) = s.turn(chat, "Find some reading for me.").await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    let admin = AdminClient::new(s.gw.clone(), s.agent.launch.admin_credential().unwrap());
    let visits = [
        (cited, "9999-01-01T03:00:00Z"),
        ("https://example.com/visited", "2026-01-01T02:00:00Z"),
        ("https://example.com/older", "2026-01-01T01:00:00Z"),
    ]
    .into_iter()
    .map(|(url, at)| {
        let mut v = visit(url, at, "Visited page");
        v["tabKind"] = json!("conversation");
        v["conversationId"] = json!(chat);
        v["butlerDriven"] = json!(true);
        v
    })
    .collect::<Vec<_>>();
    assert_eq!(
        admin
            .send(
                Method::POST,
                "/internal/browser-host/visits",
                Some(json!({"visits":visits})),
                &[]
            )
            .await?
            .status,
        200
    );
    let found = items(&s, "/browser-history/found").await?;
    let rows = found["items"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(
        (&rows[0]["url"], &rows[0]["note"], &rows[0]["kind"]),
        (
            &json!(cited),
            &json!("Read the guide first."),
            &json!("cited")
        )
    );
    assert_eq!(
        (&rows[1]["url"], &rows[1]["note"], &rows[1]["title"]),
        (
            &json!(reference),
            &json!("Next, try the reference."),
            &json!("reference")
        )
    );
    assert_eq!(
        (&rows[2]["url"], &rows[2]["note"], &rows[2]["kind"]),
        (
            &json!("https://example.com/visited"),
            &json!(null),
            &json!("visited")
        )
    );
    for row in rows {
        assert_eq!(row["conversation"], json!({"id":chat,"title":"Research"}));
    }
    assert_eq!(
        items(
            &s,
            &format!("/browser-history/found?exclude_session={chat}")
        )
        .await?["items"],
        json!([])
    );
    let path = format!("/sessions/{chat}");
    assert_eq!(
        s.gw.patch(&path, json!({"archived":true})).await?.status,
        200
    );
    assert_eq!(
        items(&s, "/browser-history/found").await?["items"],
        json!([])
    );
    assert_eq!(
        s.gw.delete(&format!("{path}?permanent=true")).await?.status,
        200
    );
    s.agent.terminate().await?;
    let data = s.sandbox.data.clone();
    let count = tokio::task::spawn_blocking(move || {
        let db =
            butler_platform::sqlite::open(data.join(butler_platform::data_paths::APP_DB)).unwrap();
        db.query_row("SELECT count(*) FROM browser_found_links", [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap()
    })
    .await
    .unwrap();
    assert_eq!(count, 0, "deleting the chat cascades to its cited links");
    s.finish().await
}
