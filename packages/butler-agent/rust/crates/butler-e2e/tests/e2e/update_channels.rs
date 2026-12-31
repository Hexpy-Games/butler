//! Updates offer only the latest stable release, in the preferred package format.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test assertions")]
use butler_e2e::e2e::{HarnessError, scenario::Setup};
use serde_json::json;

#[tokio::test]
async fn updates_offer_only_the_latest_stable_release() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = Setup::new("UPDATE-CHANNEL")?.env("BUTLER_APP_VERSION", "0.2.0-preview.3");
    let manifest = setup.sandbox.root.join("app-update-manifest.json");
    let publish = |versions: &[&str]| {
        let item = |version: &&str| {
            json!({"component":"app", "version":version,
                "channel": if version.contains('-') {"preview"} else {"stable"},
                "staging_policy":"butler-data-updates",
                "activation_policy":"user-installs-app-package",
                "rollback_policy":"not-managed-by-butler"})
        };
        let artifacts: Vec<_> = versions.iter().map(item).collect();
        std::fs::write(&manifest, json!({"artifacts":artifacts}).to_string())
    };
    let setup = setup.env("BUTLER_APP_UPDATE_MANIFEST", manifest.to_string_lossy());
    let s = setup.start().await?;
    // A saved choice and a preview offer left by an earlier version.
    let config_path = s.sandbox.data.join("butler.config.json");
    let mut config: serde_json::Value = serde_json::from_slice(&std::fs::read(&config_path)?)?;
    config["update"]["previews"] = json!("on");
    std::fs::write(&config_path, config.to_string())?;
    std::fs::create_dir_all(s.sandbox.data.join("updates"))?;
    let saved = json!({"generated_at":chrono::Utc::now().to_rfc3339(), "receive_previews":true,
        "storage_label":"updates", "raw_text_included":false,
        "components":[{"component":"app", "current_version":"0.2.0-preview.3",
            "available_version":"0.2.0-preview.4", "update_available":true, "check_state":"ok"}]});
    std::fs::write(
        s.sandbox.data.join("updates/status.json"),
        saved.to_string(),
    )?;
    let first = s.gw.get("/updates").await?;
    assert_eq!(first.data()["components"][0]["update_available"], false);

    let before = std::fs::read(&config_path)?;
    let patched =
        s.gw.patch("/settings", json!({"update_previews":false}))
            .await?;
    assert_eq!(patched.status, 200, "{}", patched.text);
    assert!(patched.data().get("update_previews").is_none());
    assert_eq!(std::fs::read(&config_path)?, before);

    let old_client = json!({"component":"app", "channel":"preview"});
    publish(&["0.3.0-preview.1", "0.2.0", "0.1.0"])?;
    let stable = s.gw.post("/updates/check", old_client.clone()).await?;
    let app = &stable.data()["components"][0];
    assert_eq!(app["check_state"], "ok", "{}", stable.text);
    assert_eq!(app["available_version"], "0.2.0");
    assert_eq!(app["update_available"], true);
    publish(&["0.1.0"])?;
    let older =
        s.gw.post("/updates/check", json!({"component":"app"}))
            .await?;
    assert_eq!(older.data()["components"][0]["update_available"], false);
    publish(&["0.3.0-preview.1"])?;
    let preview_only = s.gw.post("/updates/check", old_client).await?;
    let app = &preview_only.data()["components"][0];
    assert_eq!(app["check_state"], "unavailable", "{}", preview_only.text);
    assert_eq!(app["check_error"], "update_manifest_app_platform_missing");
    assert_eq!(app["update_available"], false);

    let butler = |args: &[&str]| s.agent.launch.command().args(args).output();
    let set = butler(&["config", "set", "user.language", "en"])?;
    assert!(set.status.success(), "{set:?}");
    let status = butler(&["status", "--json"])?;
    assert!(status.status.success(), "{status:?}");
    let status: serde_json::Value = serde_json::from_slice(&status.stdout)?;
    assert!(status["data"].get("update").is_none(), "{status}");
    s.finish().await
}

#[tokio::test]
async fn a_release_with_several_packages_offers_the_preferred_format() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = Setup::new("UPDATE-PACKAGE-FORMAT")?.env("BUTLER_APP_VERSION", "0.1.0");
    let manifest = setup.sandbox.root.join("app-update-manifest.json");
    let formats = butler_platform::app_update::package_formats();
    let entry = |format: &str| {
        json!({
            "component":"app", "version":"0.2.0", "channel":"stable",
            "platform":butler_platform::launcher::release_platform(),
            "package_format":format, "sha256":"0".repeat(64),
            "artifact_url":format!("https://example.invalid/butler-app-0.2.0.{format}"),
            "staging_policy":"butler-data-updates", "activation_policy":"user-installs-app-package",
            "rollback_policy":"not-managed-by-butler"
        })
    };
    // Manifest order never decides; a format this App cannot activate is skipped.
    let mut artifacts: Vec<_> = formats.iter().rev().map(|format| entry(format)).collect();
    artifacts.insert(0, entry("unsupported"));
    std::fs::write(&manifest, json!({"artifacts":artifacts}).to_string())?;
    let s = setup
        .env("BUTLER_APP_UPDATE_MANIFEST", manifest.to_string_lossy())
        .start()
        .await?;
    let selected = |format: &str| format!("https://example.invalid/butler-app-0.2.0.{format}");
    let check =
        s.gw.post("/updates/check", json!({"component":"app"}))
            .await?;
    assert_eq!(check.status, 200, "{}", check.text);
    assert_eq!(
        check.data()["components"][0]["artifact_url"],
        selected(formats[0])
    );
    // A release that lists only a less preferred accepted format still updates.
    let fallback = formats[formats.len() - 1];
    std::fs::write(
        &manifest,
        json!({"artifacts":[entry(fallback)]}).to_string(),
    )?;
    let check =
        s.gw.post("/updates/check", json!({"component":"app"}))
            .await?;
    assert_eq!(
        check.data()["components"][0]["artifact_url"],
        selected(fallback)
    );
    assert_eq!(check.data()["components"][0]["update_available"], true);
    s.finish().await
}
