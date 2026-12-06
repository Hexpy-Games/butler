use super::{items, visit};
use butler_e2e::e2e::{HarnessError, scenario::Setup, security::AdminClient};
use reqwest::Method;
use serde_json::json;

#[tokio::test]
async fn frequent_and_recent_pages_follow_own_visits() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = Setup::new("BROWSER-HISTORY-START")?.start().await?;
    let admin = AdminClient::new(s.gw.clone(), s.agent.launch.admin_credential().unwrap());
    let main = "https://www.example.com/main";
    let other = "https://example.com/other";
    let saved = "https://example.net/saved";
    let recent = "https://example.org/recent";
    let mut visits = Vec::new();
    for (url, days) in [
        (main, 1..=3),
        (other, 1..=2),
        (saved, 1..=4),
        (recent, 4..=5),
    ] {
        for day in days {
            visits.push(visit(url, &format!("2026-10-0{day}T01:00:00Z"), url));
        }
    }
    let mut conversation = visit(
        "https://conversation.example/",
        "2026-10-06T01:00:00Z",
        "Chat",
    );
    conversation["tabKind"] = json!("conversation");
    conversation["conversationId"] = json!("general");
    visits.push(conversation);
    let mut metadata = visit(main, "2026-10-03T01:00:00Z", "Main page");
    metadata["metadataOnly"] = json!(true);
    metadata["preview"] = json!("https://cdn.example.com/main.jpg");
    visits.push(metadata);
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
    assert_eq!(
        s.gw.post(
            "/library",
            json!({"id":"saved","kind":"bookmark","url":"https://www.example.net/bookmark",
                "title":"Saved","capturedAt":"2026-10-06T01:00:00Z"})
        )
        .await?
        .status,
        200
    );
    let frequent = items(&s, "/browser-history/frequent").await?;
    let rows = frequent["items"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        (&rows[0]["host"], &rows[0]["url"], &rows[0]["visits"]),
        (&json!("example.com"), &json!(main), &json!(5))
    );
    assert_eq!(
        (&rows[1]["url"], &rows[1]["visits"]),
        (&json!(recent), &json!(2))
    );
    let pages = items(&s, "/browser-history/recent-pages").await?;
    let rows = pages["items"].as_array().unwrap();
    assert_eq!(
        rows.iter()
            .map(|row| row["url"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [recent, saved, main, other]
    );
    assert_eq!(
        rows[2]["preview"],
        format!("/browser-history/previews/{}", rows[2]["id"])
    );

    s.agent.terminate().await?;
    let data = s.sandbox.data.clone();
    tokio::task::spawn_blocking(move || {
        let db =
            butler_platform::sqlite::open(data.join(butler_platform::data_paths::APP_DB)).unwrap();
        db.execute_batch(
            "BEGIN;
            DROP INDEX browser_history_url_own_latest;
            DROP INDEX browser_history_url_own_visits;
            DROP TABLE browser_found_links;
            DROP TABLE browser_history_migration;
            ALTER TABLE browser_history DROP COLUMN preview;
            ALTER TABLE browser_history_url DROP COLUMN preview;
            ALTER TABLE browser_history_url DROP COLUMN own_visits;
            ALTER TABLE browser_history_url DROP COLUMN own_last_visit;
            INSERT INTO messages(id,chat_id,role,text,status,created_at,updated_at)
            VALUES('prior-answer','general','assistant','Read the [guide](https://example.com/guide).',
                   'delivered','2026-10-06T01:00:00Z','2026-10-06T01:00:00Z');
            COMMIT;",
        )
        .unwrap();
    })
    .await
    .unwrap();
    s.gw = s.agent.start_again().await?;
    assert_eq!(items(&s, "/browser-history/frequent").await?, frequent);
    assert_eq!(
        items(&s, "/browser-history/found").await?["items"][0]["note"],
        "Read the guide."
    );
    let mut backfilled = pages;
    backfilled["items"][2]["preview"] = json!(null);
    assert_eq!(
        items(&s, "/browser-history/recent-pages").await?,
        backfilled
    );

    assert_eq!(
        s.gw.post("/browser-history/delete-url", json!({"url":main}))
            .await?
            .status,
        200
    );
    let frequent = items(&s, "/browser-history/frequent").await?;
    assert_eq!(
        (
            &frequent["items"][1]["url"],
            &frequent["items"][1]["visits"]
        ),
        (&json!(other), &json!(2))
    );
    let pages = items(&s, "/browser-history/recent-pages").await?;
    assert_eq!(
        pages["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["url"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [recent, saved, other]
    );
    s.finish().await
}
