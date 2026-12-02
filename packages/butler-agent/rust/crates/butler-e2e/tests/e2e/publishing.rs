//! Stub-cloud publishing through the Library routes.
#![allow(clippy::unwrap_used, reason = "test assertions")]

use butler_e2e::e2e::{
    HarnessError, fake_butler_cloud::FakeButlerCloud, scenario::Setup, security::AdminClient,
};
use reqwest::Method;
use serde_json::json;
use sha2::{Digest, Sha256};

#[tokio::test]
async fn publishing_01_off_by_default_makes_no_request() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let fake = FakeButlerCloud::start().await?;
    let setup = Setup::new("PUBLISH-01")?.env("BUTLER_CLOUD_API_URL", &fake.url);
    std::fs::create_dir_all(setup.sandbox.data.join("gateways"))?;
    std::fs::write(
        setup.sandbox.data.join("gateways/app.json"),
        json!({"config": {"butlerAccountEnabled": false}}).to_string(),
    )?;
    let s = setup.start().await?;
    let reply = s.gw.post("/library/output-x/publish", json!({})).await?;
    assert_eq!(reply.status, 404);
    assert_eq!(reply.error_code(), Some("butler_account_disabled"));
    let reply = s.gw.get("/publishing").await?;
    assert_eq!(reply.status, 404);
    assert_eq!(reply.error_code(), Some("butler_account_disabled"));
    assert_eq!(fake.seen(), [] as [String; 0]);
    s.finish().await
}

#[tokio::test]
async fn publishing_02_signed_out() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let fake = FakeButlerCloud::start().await?;
    let setup = Setup::new("PUBLISH-02")?.env("BUTLER_CLOUD_API_URL", &fake.url);
    std::fs::create_dir_all(setup.sandbox.data.join("gateways"))?;
    std::fs::write(
        setup.sandbox.data.join("gateways/app.json"),
        json!({"config": {"butlerAccountEnabled": true}}).to_string(),
    )?;
    let s = setup.start().await?;
    let reply = s.gw.get("/publishing").await?;
    assert_eq!(reply.status, 200);
    assert_eq!(reply.data(), &json!({"signed_in": false}));
    let reply = s.gw.post("/library/output-x/publish", json!({})).await?;
    assert_eq!(reply.status, 401);
    assert_eq!(reply.error_code(), Some("butler_account_signed_out"));
    assert_eq!(fake.seen(), [] as [String; 0]);
    s.finish().await
}

#[tokio::test]
async fn publishing_03_share_link_access_and_delete() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let fake = FakeButlerCloud::start().await?;
    let setup = Setup::new("PUBLISH-03")?
        .env("BUTLER_CLOUD_API_URL", &fake.url)
        .stub_cassette(crate::browser_outputs::stub::cassette()?);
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

    s.turn("general", "Publish").await?;
    let item = format!("output-{:x}", Sha256::digest(b"general\0site"));
    let item_path = format!("/library/{item}");
    let path = format!("{item_path}/publish");
    let url = "https://pages.test/p/k7m2q9xd4b3hn/";
    let upload_count = || {
        fake.seen()
            .iter()
            .filter(|line| line.starts_with("PUT /v1/pages/k7m2q9xd4b3hn/blobs/"))
            .count()
    };

    let preview = s.gw.get(&path).await?;
    assert_eq!(preview.status, 200, "{}", preview.text);
    assert_eq!(preview.data()["file_count"], 2);
    let reply = s.gw.post(&path, json!({"access": "owner"})).await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    assert_eq!(reply.data()["url"], url);
    assert_eq!(reply.data()["access"], "owner");
    assert_eq!(upload_count(), 2);
    assert_eq!(s.gw.get(&item_path).await?.data()["published"]["url"], url);

    assert_eq!(
        s.gw.get(&item_path).await?.data()["published"]["access"],
        "owner"
    );

    let reply =
        s.gw.send(
            Method::PUT,
            &path,
            Some(json!({"access":"link"}).to_string()),
        )
        .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    assert_eq!(reply.data()["url"], url);
    assert_eq!(
        s.gw.get(&item_path).await?.data()["published"]["access"],
        "link"
    );

    let reply =
        s.gw.send(
            Method::PUT,
            &path,
            Some(json!({"access":"owner"}).to_string()),
        )
        .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    assert_eq!(reply.data()["url"], url);
    assert!(
        fake.seen()
            .contains(&"PUT /v1/pages/k7m2q9xd4b3hn/access".to_owned())
    );

    s.turn("general", "Fix").await?;
    assert_eq!(s.gw.get(&item_path).await?.data()["published"]["url"], url);
    let reply = s.gw.post(&path, json!({})).await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    assert_eq!(
        s.gw.get(&item_path).await?.data()["published"]["access"],
        "owner"
    );
    assert_eq!(upload_count(), 3);
    let pages = s.gw.get("/publishing/pages").await?;
    assert_eq!(pages.data()["pages"][0]["item_id"], item);

    let reply = s.gw.delete(&path).await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    assert!(
        s.gw.get(&item_path)
            .await?
            .data()
            .get("published")
            .is_none()
    );
    assert!(
        fake.seen()
            .contains(&"DELETE /v1/pages/k7m2q9xd4b3hn".to_owned())
    );
    s.finish().await
}

#[tokio::test]
async fn publishing_04_documents_and_files() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let fake = FakeButlerCloud::start().await?;
    let setup = Setup::new("PUBLISH-04")?.env("BUTLER_CLOUD_API_URL", &fake.url);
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

    let doc =
        s.gw.post(
            "/documents",
            json!({"title":"Memo","body":"Hello","author":"butler","chat_id":"general"}),
        )
        .await?;
    assert_eq!(doc.status, 200, "{}", doc.text);
    let path = format!("/library/{}/publish", doc.data()["id"].as_str().unwrap());
    let preview = s.gw.get(&path).await?;
    assert_eq!(preview.status, 200, "{}", preview.text);
    assert_eq!(preview.data(), &json!({"signed_in": true}));

    let html = "<!doctype html><p>Hello</p>";
    let reply = s.gw.post(&path, json!({"html": html})).await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    assert!(fake.seen().contains(&format!(
        "PUT /v1/pages/k7m2q9xd4b3hn/blobs/{:x}",
        Sha256::digest(html.as_bytes())
    )));
    let doc_id = doc.data()["id"].as_str().unwrap();
    let edit =
        s.gw.send(
            Method::PUT,
            &format!("/documents/{doc_id}"),
            Some(json!({"expected_rev": 1, "body": "Hello again", "author": "user"}).to_string()),
        )
        .await?;
    assert_eq!(edit.status, 200, "{}", edit.text);
    let shared = s.gw.get(&format!("/library/{doc_id}")).await?;
    assert_eq!(shared.data()["published"]["url"], "https://pages.test/p/k7m2q9xd4b3hn/");
    let reply = s.gw.post(&path, json!({})).await?;
    assert_eq!(reply.status, 400, "{}", reply.text);
    assert_eq!(reply.error_code(), Some("not_publishable"));

    let png = crate::image_only::proof::upload_png();
    let upload =
        s.gw.upload("number.png", "image/png", &png, Some("general"))
            .await?;
    assert_eq!(upload.status, 201, "{}", upload.text);
    let file = &upload.data()["file"];
    let item =
        s.gw.post(
            "/library",
            json!({"id": "document-number", "kind": "document", "title": "number.png", "url": file["url"],
                "file": file, "capturedAt": "2026-12-01T00:00:00Z"}),
        )
        .await?;
    assert_eq!(item.status, 200, "{}", item.text);
    let path = format!("/library/{}/publish", item.data()["id"].as_str().unwrap());
    let reply = s.gw.post(&path, json!({})).await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    s.finish().await
}
