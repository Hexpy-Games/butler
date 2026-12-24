//! The chat result names its 서랍 card, and the delivered file shares as a page.
//! The chat result still names that card after the chat is archived.
use super::{deliver, documents, last, run_turn, stub, write};
use butler_e2e::e2e::{
    HarnessError, cassette::Cassette, fake_butler_cloud::FakeButlerCloud, scenario::Setup,
    security::AdminClient,
};
use reqwest::Method;
use serde_json::json;
use sha2::{Digest, Sha256};

#[tokio::test]
async fn delivered_html_shares_as_a_page() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let html = "<!doctype html><h1>Trip</h1>";
    let (url, script, _server) = stub::start().await?;
    *script.steps.lock().unwrap() = [
        write("trip.html", html),
        deliver("trip.html", "Trip"),
        stub::done(),
    ]
    .into();
    let fake = FakeButlerCloud::start().await?;
    let setup = Setup::new("DELIVERABLE-SHARE")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .env("BUTLER_CLOUD_API_URL", &fake.url);
    std::fs::create_dir_all(setup.sandbox.data.join("gateways"))?;
    std::fs::write(
        setup.sandbox.data.join("gateways/app.json"),
        json!({"config": {"butlerAccountEnabled": true}}).to_string(),
    )?;
    let s = setup.start().await?;
    let app = AdminClient::new(s.gw.clone(), s.agent.launch.admin_credential().unwrap());
    let reply = app
        .send(
            Method::POST,
            "/setup/butler-account",
            Some(json!({"action": "verify", "email": "user@example.com", "code": "123456"})),
            &[],
        )
        .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    run_turn(&s, &script, "Make a page.").await?;
    let message = last(&s).await?;
    let library_id = message["artifacts"][0]["library_id"].as_str().unwrap();
    let docs = documents(&s).await?;
    assert_eq!(docs[0]["file"]["mime_type"], "text/html", "{docs:?}");
    assert_eq!(docs[0]["id"], library_id);
    let reply = s.gw.get(&format!("/library/{library_id}")).await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    let path = format!("/library/{library_id}/publish");
    let reply = s.gw.post(&path, json!({})).await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    assert!(fake.seen().contains(&format!(
        "PUT /v1/pages/k7m2q9xd4b3hn/blobs/{:x}",
        Sha256::digest(html.as_bytes())
    )));
    let reply =
        s.gw.post("/sessions/general/clear", json!({"title": "Archived"}))
            .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    let archived = reply.data()["archived_session"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let messages = s.gw.messages(&archived).await?;
    let kept = messages.iter().find(|m| m["id"] == message["id"]).unwrap();
    assert_eq!(kept["artifacts"][0]["library_id"], library_id);
    let reply =
        s.gw.get(&format!("/artifacts?session_id={archived}"))
            .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    assert_eq!(reply.data()["artifacts"][0]["library_id"], library_id);
    s.finish().await
}
