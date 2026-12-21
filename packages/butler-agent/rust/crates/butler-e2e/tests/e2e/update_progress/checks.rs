//! Checking a feed never means that an available update failed to install.
use butler_e2e::e2e::{HarnessError, scenario::Setup};
use serde_json::json;

#[tokio::test]
async fn fresh_preview_missing_platform_and_unreachable_feed_stay_calm() -> Result<(), HarnessError>
{
    butler_e2e::gate!();
    let setup = Setup::new("UPDATE-CHECK-CALM")?.env("BUTLER_APP_VERSION", "0.1.0-preview.11");
    let manifest = setup.sandbox.root.join("manifest.json");
    std::fs::write(
        &manifest,
        json!({"artifacts":[{
            "component":"app", "version":"0.0.9", "channel":"stable",
            "platform":"missing-platform"
        }]})
        .to_string(),
    )?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let source = format!("http://{}/manifest", listener.local_addr()?);
    let served = manifest.clone();
    let feed = axum::Router::new().route(
        "/manifest",
        axum::routing::get(move || {
            let path = served.clone();
            async move { tokio::fs::read(path).await.unwrap_or_default() }
        }),
    );
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, feed).await;
    });
    let s = setup
        .env("BUTLER_APP_UPDATE_MANIFEST", source)
        .start()
        .await?;
    let request = json!({"component":"app", "channel":"stable"});
    let result = s.gw.post("/updates/check", request.clone()).await?;
    assert_eq!(result.status, 200, "{}", result.text);
    let view = result.data();
    assert_eq!(view["components"][0]["current_version"], "0.1.0-preview.11");
    assert_eq!(view["components"][0]["check_state"], "unavailable");
    assert_eq!(
        view["components"][0]["check_error"],
        "update_manifest_app_platform_missing"
    );
    assert_eq!(view["components"][0]["update_available"], false);
    assert_eq!(view["progress"]["stage"], "completed");
    assert!(view["progress"]["error_code"].is_null());
    let apply = s.gw.post("/updates/apply", request.clone()).await?;
    assert_eq!(
        apply.error_code(),
        Some("update_manifest_app_platform_missing")
    );
    assert_eq!(
        s.gw.get("/updates").await?.data()["progress"]["stage"],
        "completed"
    );
    // A subsequent check recovers without ever producing a failure revision.
    std::fs::write(
        &manifest,
        json!({"artifacts":[{
            "component":"app", "version":"0.0.9", "channel":"stable",
            "platform":butler_platform::launcher::release_platform(),
            "staging_policy":"butler-data-updates", "activation_policy":"user-installs-app-package",
            "rollback_policy":"not-managed-by-butler"
        }]})
        .to_string(),
    )?;
    let recovered = s.gw.post("/updates/check", request.clone()).await?;
    assert_eq!(recovered.status, 200, "{}", recovered.text);
    assert_eq!(recovered.data()["components"][0]["check_state"], "ok");
    assert_eq!(recovered.data()["components"][0]["update_available"], false);
    assert_eq!(recovered.data()["progress"]["stage"], "completed");
    task.abort();
    let _ = task.await;
    let check = s.gw.post("/updates/check", request).await?;
    assert_eq!(check.status, 200, "{}", check.text);
    assert_eq!(
        check.data()["components"][0]["check_error"],
        "update_manifest_unavailable"
    );
    assert_eq!(check.data()["progress"]["stage"], "completed");
    let events = s.gw.events_since(0).await?;
    assert!(
        events
            .iter()
            .filter(|e| e["type"] == "updates.progress")
            .all(|e| e["payload"]["progress"]["stage"] != "failed")
    );
    s.finish().await
}

pub(super) async fn failed_download(
    gw: &butler_e2e::e2e::gateway::Gateway,
    seed_cursor: u64,
) -> Result<(), HarnessError> {
    let events = super::subscribe(gw, seed_cursor).await?;
    let result = gw
        .post("/updates/apply", json!({"component":"app"}))
        .await?;
    assert_eq!(result.error_code(), Some("update_artifact_unavailable"));
    super::wait(&events, "failed").await?;
    let response = gw.get("/updates").await?;
    let view = response.data();
    assert_eq!(view["components"][0]["update_available"], true);
    assert_eq!(view["progress"]["stage"], "failed");
    assert_eq!(
        view["progress"]["error_code"],
        "update_artifact_unavailable"
    );
    Ok(())
}

#[tokio::test]
async fn unsupported_local_build_has_no_update_progress() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("UPDATE-UNSUPPORTED")?
        .env("BUTLER_APP_VERSION", "")
        .start()
        .await?;
    for path in ["/updates/check", "/updates/apply"] {
        let response = s.gw.post(path, json!({"component":"app"})).await?;
        assert_eq!(response.error_code(), Some("app_version_unavailable"));
    }
    assert!(
        s.gw.events_since(0)
            .await?
            .iter()
            .all(|event| event["type"] != "updates.progress")
    );
    s.finish().await
}

#[tokio::test]
async fn store_build_checks_the_store_not_the_manifest() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let requests = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = requests.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let source = format!("http://{}/manifest", listener.local_addr()?);
    let feed = axum::Router::new().route("/manifest", axum::routing::get(move || {
        counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        async { axum::Json(json!({"artifacts":[{
            "component":"app", "version":"99.0.0", "channel":"stable",
            "platform":butler_platform::launcher::release_platform(),
            "staging_policy":"butler-data-updates", "activation_policy":"user-installs-app-package",
            "rollback_policy":"not-managed-by-butler"
        }]})) }
    }));
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, feed).await;
    });
    let s = Setup::new("UPDATE-STORE")?
        .env("BUTLER_APP_VERSION", "1.0.0")
        .env("BUTLER_APP_STORE_BUILD", "1")
        .env("BUTLER_APP_UPDATE_MANIFEST", source)
        .start()
        .await?;
    let request = json!({"component":"app"});
    let response = s.gw.post("/updates/check", request.clone()).await?;
    {
        assert_eq!(response.status, 200, "{}", response.text);
        let view = response.data();
        let status = &view["components"][0];
        assert_eq!(status["check_state"], "unavailable");
        assert_eq!(status["check_error"], "update_store_unavailable");
        assert_eq!(status["updater_owner"], "store");
        assert_eq!(status["update_available"], false);
        assert_eq!(status["current_version"], "1.0.0");
    }
    assert_eq!(
        s.gw.post("/updates/apply", request).await?.error_code(),
        Some("update_store_unavailable")
    );
    assert!(!s.sandbox.data.join("updates/staged").exists());
    let artifacts = s.sandbox.data.join("updates/artifacts");
    assert!(!artifacts.exists() || std::fs::read_dir(artifacts)?.next().is_none());
    s.finish().await?;
    assert_eq!(requests.load(std::sync::atomic::Ordering::SeqCst), 0);
    task.abort();
    let _ = task.await;
    Ok(())
}

#[tokio::test]
async fn store_build_install_and_agent_update_print_guidance() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = Setup::new("UPDATE-STORE-CLI")?;
    let agent_home = setup.sandbox.root.join("agent-home");
    let archive = setup.sandbox.root.join("agent.tar.gz");
    let s = setup
        .env("BUTLER_APP_STORE_BUILD", "1")
        .env("BUTLER_AGENT_HOME", agent_home.to_string_lossy())
        .env("BUTLER_UPDATE_MANIFEST", "http://127.0.0.1:0/manifest")
        .start()
        .await?;

    let install = s
        .agent
        .cli_async(&["install", "--from", &archive.to_string_lossy()])
        .await?;
    assert_eq!(install.code, Some(0), "{}", install.stderr);
    assert!(install.stdout.contains(
        "Microsoft Store 버전은 Store에서 설치하세요. / Install the Microsoft Store version from the Store."
    ));
    assert!(!agent_home.exists());

    let update = s.agent.cli_async(&["update", "--apply", "--yes"]).await?;
    assert_eq!(update.code, Some(0), "{}", update.stderr);
    assert!(update.stdout.contains(
        "Microsoft Store 버전은 Store가 업데이트합니다. 지금 받으려면 Store의 라이브러리를 여세요. / The Store keeps the Microsoft Store version up to date. To update now, open Library in the Store."
    ));
    assert!(!agent_home.exists());
    s.finish().await
}
