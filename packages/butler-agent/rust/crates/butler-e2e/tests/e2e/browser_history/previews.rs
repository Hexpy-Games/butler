use super::{items, visit};
use butler_e2e::e2e::{
    HarnessError, fake_servers::FakeServer, scenario::Setup, security::AdminClient,
};
use reqwest::Method;
use serde_json::json;

#[tokio::test]
async fn preview_image_fetched_once_and_guarded() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let site = FakeServer::favicons().await?;
    let s = Setup::new("BROWSER-HISTORY-PREVIEWS")?
        .env("BUTLER_E2E_FAVICON_ORIGIN", &site.base_url)
        .start()
        .await?;
    let admin = AdminClient::new(s.gw.clone(), s.agent.launch.admin_credential().unwrap());
    let private = site.base_url.replacen("http:", "https:", 1);
    let mut visits = Vec::new();
    for (page, preview) in [
        ("image", format!("{}/preview.png", site.base_url)),
        ("private", format!("{private}/favicon.ico")),
        ("http", "http://example.com/image.png".into()),
    ] {
        let row = visit(
            &format!("https://example.com/{page}"),
            "2026-10-01T00:00:00Z",
            page,
        );
        let mut metadata = row.clone();
        metadata["metadataOnly"] = json!(true);
        metadata["preview"] = json!(preview);
        visits.extend([row, metadata]);
    }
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
    let pages = items(&s, "/browser-history/recent-pages").await?;
    let pages = pages["items"].as_array().unwrap();
    let path = |title| {
        pages.iter().find(|row| row["title"] == title).unwrap()["preview"]
            .as_str()
            .unwrap()
    };
    let reply =
        s.gw.http()
            .get(format!("{}{}", s.gw.base, path("image")))
            .bearer_auth(&s.gw.token)
            .send()
            .await?;
    assert_eq!(reply.status(), 200);
    assert_eq!(reply.headers()["content-type"], "image/jpeg");
    let jpeg = reply.bytes().await?;
    let image = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg).unwrap();
    assert_eq!(image.width(), 640);
    assert_eq!(site.seen().len(), 1);
    assert_eq!(s.gw.get(path("image")).await?.status, 200);
    for blocked in ["private", "http"] {
        assert_eq!(s.gw.get(path(blocked)).await?.status, 404);
    }
    assert_eq!(site.seen().len(), 1);
    s.finish().await
}
