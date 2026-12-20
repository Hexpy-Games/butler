//! Guard denials and the idle reap of the headless browser.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
use super::{
    backend,
    support::{admin, browser_processes, call, node, open, publish_as, selected, setup},
    text,
};
use crate::idle_resources::writes::quiet_after_settle;
use butler_e2e::e2e::HarnessError;
use serde_json::{Value, json};
use std::time::Duration;

pub(super) async fn guard_denials(
    admin: &butler_e2e::e2e::security::AdminClient,
    s: &butler_e2e::e2e::scenario::Scenario,
    tab: &Value,
    url: &str,
) -> Result<(), HarnessError> {
    let me = "general";
    // No signed-in headless: the profile is in-memory and signed-out only.
    let signed = call(
        admin,
        me,
        "tab.open",
        &Value::Null,
        json!({"url":url,"signed_in":true}),
    )
    .await?;
    assert_eq!(signed["reason"], "signed_in_unavailable", "{signed}");
    // Another conversation never reaches this tab.
    let foreign = call(admin, "other", "tab.observe", tab, json!({})).await?;
    assert_eq!(foreign["reason"], "not_your_tab", "{foreign}");
    // file:, link-local and private LAN destinations are refused before opening.
    for denied in [
        "file:///etc/hosts",
        "http://169.254.169.254/",
        "http://10.0.0.1/", // privacy-hygiene: allow-private-ip (LAN-denial fixture)
    ] {
        let reply = admin
            .send(
                reqwest::Method::POST,
                "/internal/browser/calls",
                Some(json!({"op":"tab.open","session":me,"args":{"url":denied}})),
                &[],
            )
            .await?;
        assert_eq!(reply.status, 400, "{denied}: {}", reply.text);
    }
    // A page link to file: never navigates.
    let page = call(admin, me, "tab.observe", tab, json!({"include_image":true})).await?;
    let local = node(&page, "link", "Local file")["ref"].clone();
    let steps = json!([{"action":"click","ref":local}]);
    let prepared = call(
        admin,
        me,
        "tab.prepare",
        tab,
        json!({"observation":page["obs"],"steps":steps}),
    )
    .await?;
    call(
        admin,
        me,
        "tab.act",
        tab,
        json!({"observation":page["obs"],"steps":steps,"prepared_steps":prepared["steps"]}),
    )
    .await?;
    let still = call(admin, me, "tab.observe", tab, json!({"settle":true})).await?;
    assert_eq!(still["url"], url, "{still}");
    // A name that resolves to loopback (DNS rebinding's shape) closes the tab.
    let rebind = node(&still, "link", "Loopback by name")["ref"].clone();
    let steps = json!([{"action":"click","ref":rebind}]);
    let prepared = call(
        admin,
        me,
        "tab.prepare",
        tab,
        json!({"observation":still["obs"],"steps":steps}),
    )
    .await?;
    call(
        admin,
        me,
        "tab.act",
        tab,
        json!({"observation":still["obs"],"steps":steps,"prepared_steps":prepared["steps"]}),
    )
    .await?;
    let mut gone = Value::Null;
    for _ in 0..50 {
        gone = call(admin, me, "tab.observe", tab, json!({})).await?;
        if gone["reason"] == "not_your_tab" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(
        gone["reason"], "not_your_tab",
        "a guarded navigation closes the tab: {gone}"
    );
    // The private-address link does the same on a fresh tab.
    let fresh = open(admin, me, url).await?;
    let page = call(
        admin,
        me,
        "tab.observe",
        &fresh["tab"],
        json!({"include_image":true}),
    )
    .await?;
    let private = node(&page, "link", "Private address")["ref"].clone();
    let steps = json!([{"action":"click","ref":private}]);
    let prepared = call(
        admin,
        me,
        "tab.prepare",
        &fresh["tab"],
        json!({"observation":page["obs"],"steps":steps}),
    )
    .await?;
    call(
        admin,
        me,
        "tab.act",
        &fresh["tab"],
        json!({"observation":page["obs"],"steps":steps,"prepared_steps":prepared["steps"]}),
    )
    .await?;
    for _ in 0..50 {
        gone = call(admin, me, "tab.observe", &fresh["tab"], json!({})).await?;
        if gone["reason"] == "not_your_tab" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(gone["reason"], "not_your_tab", "{gone}");
    let _ = s;
    Ok(())
}

/// No browser process and no writes once the last tab is 60 s gone.
pub(super) async fn idle_reap(s: &butler_e2e::e2e::scenario::Scenario) -> Result<(), HarnessError> {
    let admin = admin(s);
    let listed = call(&admin, "general", "tabs.list", &Value::Null, json!({})).await?;
    for tab in listed["tabs"].as_array().unwrap() {
        call(&admin, "general", "tab.close", &tab["id"], json!({})).await?;
    }
    let marker = s.sandbox.data.to_string_lossy().into_owned();
    let started = tokio::time::Instant::now();
    assert!(
        !browser_processes(&marker).is_empty(),
        "the browser runs until the reap"
    );
    // Process inspection also takes time; enforce the grace in wall time.
    let mut polls = 0;
    tokio::time::timeout(Duration::from_secs(90), async {
        while !browser_processes(&marker).is_empty() {
            polls += 1;
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    })
    .await
    .expect("the browser process tree ends within 90 s");
    assert!(
        started.elapsed() >= Duration::from_secs(50),
        "reaped after {:?}, before the 60 s grace",
        started.elapsed()
    );
    let elapsed_ms = started.elapsed().as_millis();
    let root = super::support::state_root(&s.sandbox.data);
    let profiles = std::fs::read_dir(&root)?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("profile-"))
        .count();
    assert_eq!(profiles, 0, "the throwaway profile is removed");
    let sample = async || {
        let before = backend::tree(&s.sandbox.data);
        Ok::<_, HarnessError>(before)
    };
    let (_, before) = quiet_after_settle(
        &s.sandbox.data,
        Some(&s.gw),
        &[],
        sample,
        Duration::from_secs(2),
    )
    .await?;
    assert_eq!(
        backend::tree(&s.sandbox.data),
        before,
        "no writes while idle"
    );
    if let Some(dir) = std::env::var_os("BUTLER_E2E_BROWSER_EVIDENCE") {
        std::fs::create_dir_all(&dir)?;
        std::fs::write(
            std::path::Path::new(&dir).join("idle-reap.json"),
            json!({"elapsed_ms":elapsed_ms,"polls":polls,"processes":browser_processes(&marker),"profiles":profiles,"no_writes_for_seconds":2}).to_string(),
        )?;
    }
    Ok(())
}

/// A page whose frames reach outside policy: a name that never resolves and a
/// private address.
pub(crate) const DEAD_FRAMES: &str = r#"<!doctype html><meta charset="utf-8"><title>Dead frames fixture</title>
<main><h1>Dead frames</h1><p>The page text stays readable.</p>
<iframe src="https://unresolvable.invalid/"></iframe>
<iframe src="http://10.0.0.1/"></iframe><!-- privacy-hygiene: allow-private-ip (LAN-denial fixture) -->
</main>"#;

#[tokio::test]
async fn blocked_frames_keep_the_page() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(selected(), "BUTLER_E2E_BROWSER_BACKEND=headless not set");
    let s = setup("BROWSER-HEADLESS-BLOCKED-FRAMES")?.start().await?;
    let admin = admin(&s);
    let (_, url) = publish_as(&s, "Publish dead frames").await?;
    let me = "general";
    let opened = open(&admin, me, &url).await?;
    assert_eq!(opened["status"], "ok", "{opened}");
    let tab = opened["tab"].clone();
    // Both frame requests are blocked; the page around them stays open and readable.
    let page = call(&admin, me, "tab.observe", &tab, json!({"settle":true})).await?;
    assert_eq!(page["status"], "ok", "{page}");
    assert!(
        text(&page).contains("The page text stays readable."),
        "{page}"
    );
    assert_eq!(page["frames"].as_array().map(Vec::len), Some(3), "{page}");
    let listed = call(&admin, me, "tabs.list", &Value::Null, json!({})).await?;
    assert!(
        listed["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["id"] == tab),
        "{listed}"
    );
    s.finish().await
}

pub(crate) const VITE: [(&str, &str); 3] = [
    (
        "index.html",
        r#"<!doctype html><script type="module" src="/assets/app.js"></script><h1>Vite</h1>"#,
    ),
    (
        "assets/app.js",
        r#"import("/assets/chunk.js").then(m => m.ready());"#,
    ),
    (
        "assets/chunk.js",
        r#"export function ready() { document.querySelector("h1").textContent = "Vite ready"; }"#,
    ),
];

#[tokio::test]
async fn vite_output_loads_root_absolute_assets() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(selected(), "BUTLER_E2E_BROWSER_BACKEND=headless not set");
    let s = setup("BROWSER-HEADLESS-VITE")?.start().await?;
    let admin = admin(&s);
    let (_, url) = publish_as(&s, "Publish vite").await?;
    let me = "general";
    let opened = open(&admin, me, &url).await?;
    assert_eq!(opened["status"], "ok", "{opened}");
    let tab = opened["tab"].clone();
    let page = call(&admin, me, "tab.observe", &tab, json!({"settle":true})).await?;
    assert_eq!(page["status"], "ok", "{page}");
    assert!(text(&page).contains("Vite ready"), "{page}");
    s.finish().await
}
