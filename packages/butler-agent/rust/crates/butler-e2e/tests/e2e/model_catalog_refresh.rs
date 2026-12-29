#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test assertions")]

use std::{
    future::Future,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use butler_e2e::e2e::{
    HarnessError,
    fake_servers::{ChatBehavior, FakeServer},
    fixtures,
    gateway::Gateway,
    scenario::{Fixture, Setup},
    static_catalog::routine_model,
};
use serde_json::{Value, json};
use tokio::sync::Notify;
use tokio_util::task::AbortOnDropHandle;

const BUILT_IN: &[u8] =
    include_bytes!("../../../butler-models/src/models/catalog/static-catalog.json");
const NEXT: &str = "qwen/e2e-next";

#[tokio::test]
async fn a_newer_catalog_applies_without_restart_and_survives_offline() -> Result<(), HarnessError>
{
    butler_e2e::gate!();
    let (newer, fallback) = newer_catalog()?;
    let mut repaired: Value = serde_json::from_slice(&newer)?;
    repaired["updated_at"] = json!("2098-01-01T00:00:00Z");
    let next = repaired["models"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["model_ref"] == NEXT)
        .unwrap();
    next["display_name"] = json!("E2E Repaired");
    let repaired = serde_json::to_vec(&repaired)?;
    let body = Arc::new(Mutex::new(newer.clone()));
    let requests = Arc::new(AtomicUsize::new(0));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let source = format!("http://{}/catalog", listener.local_addr()?);
    let served = body.clone();
    let counted = requests.clone();
    let release = Arc::new(Notify::new());
    let released = release.clone();
    let feed = axum::Router::new().route(
        "/catalog",
        axum::routing::get(move || {
            let bytes = served.lock().unwrap().clone();
            let first = counted.fetch_add(1, Ordering::SeqCst) == 0;
            let released = released.clone();
            async move {
                if first {
                    released.notified().await;
                }
                bytes
            }
        }),
    );
    let task = AbortOnDropHandle::new(tokio::spawn(async move {
        let _ = axum::serve(listener, feed).await;
    }));
    let provider = FakeServer::local_models(ChatBehavior::default()).await?;
    let setup = Setup::new("MODEL-CATALOG-REFRESH")?
        .fixture(Fixture::Empty)
        .env("BUTLER_MODEL_CATALOG_URL", source);
    fixtures::scheduler_ran_today(&setup.sandbox.data, fixtures::FIXTURE_TIME)?;
    fixtures::onboarding_complete(&setup.sandbox.data)?;
    let routine = routine_model("qwen");
    let (_, model_id) = routine.split_once('/').unwrap();
    std::fs::write(
        setup.sandbox.data.join("butler.config.json"),
        json!({"models":{"registered":[{
            "provider_id":"qwen", "model_id":model_id, "auth_type":"api_key",
            "credential_id":"qwen-e2e", "api_base_url":format!("{}/v1", provider.base_url)
        }]}})
        .to_string(),
    )?;
    std::fs::create_dir_all(setup.sandbox.data.join("auth"))?;
    std::fs::write(
        setup.sandbox.data.join("auth/model-provider-credentials.json"),
        json!({"credentials":[{"id":"qwen-e2e", "provider_id":"qwen", "auth_type":"api_key", "secret":"e2e-placeholder"}]}).to_string(),
    )?;
    // Do not save any settings here. Saving pins the current model as the user's choice.
    let mut scenario = setup.start().await?;
    release.notify_one();
    let models = wait_for(|| async {
        let models = catalog_models(&scenario.gw).await?;
        Ok(models
            .iter()
            .any(|row| row["model_ref"] == NEXT)
            .then_some(models))
    })
    .await?;
    let next = models.iter().find(|row| row["model_ref"] == NEXT).unwrap();
    assert!(next.get("api_base_url").is_none(), "{next}");
    let image_settings = scenario.gw.get("/settings/image-model").await?;
    assert_eq!(image_settings.status, 200, "{}", image_settings.text);
    let image_models = image_settings.data()["models"].as_array().unwrap();
    for built_in in fallback {
        let is_image = built_in.get("image_output").is_some();
        let candidates = if is_image { image_models } else { &models };
        let row = candidates
            .iter()
            .find(|row| row["model_ref"] == built_in["model_ref"])
            .unwrap();
        assert_eq!(row["display_name"], built_in["display_name"]);
        if is_image {
            assert_eq!(row["sizes"], built_in["image_output"]["sizes"]);
        } else {
            assert!(row.get("image_output").is_none(), "{row}");
        }
    }
    wait_for(|| async {
        let events = scenario.gw.events_since(0).await?;
        Ok(events
            .iter()
            .any(|event| event["type"] == "model_catalog.updated")
            .then_some(()))
    })
    .await?;
    let (_, turn) = scenario.turn("general", "Reply with one word.").await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    let chat_requests = provider.chat_requests();
    let turn_requests: Vec<_> = chat_requests
        .iter()
        .filter(|request| request["tools"].is_array())
        .collect();
    assert!(!turn_requests.is_empty(), "no turn requests");
    for request in turn_requests {
        assert_eq!(request["model"], "e2e-next");
    }

    let cache = scenario.sandbox.data.join("cache/model-catalog.json");
    let modified = std::fs::metadata(&cache)?.modified()?;
    for (index, (bytes, name)) in [
        (newer, "E2E Next"),
        (br#"{"format":1"#.to_vec(), "E2E Next"),
        (BUILT_IN.to_vec(), "E2E Next"),
        (repaired, "E2E Repaired"),
    ]
    .into_iter()
    .enumerate()
    {
        let prior = requests.load(Ordering::SeqCst);
        *body.lock().unwrap() = bytes;
        scenario.restart().await?;
        wait_for(|| async { Ok((requests.load(Ordering::SeqCst) > prior).then_some(())) }).await?;
        tokio::time::sleep(Duration::from_secs(1)).await;
        if name == "E2E Repaired" {
            wait_for(|| async {
                Ok(catalog_models(&scenario.gw)
                    .await?
                    .iter()
                    .any(|row| row["model_ref"] == NEXT && row["display_name"] == name)
                    .then_some(()))
            })
            .await?;
        }
        assert!(
            catalog_models(&scenario.gw)
                .await?
                .iter()
                .any(|row| row["model_ref"] == NEXT && row["display_name"] == name)
        );
        if index == 0 {
            assert_eq!(std::fs::metadata(&cache)?.modified()?, modified);
        }
    }
    task.abort();
    let _ = task.await;
    scenario.restart().await?;
    assert!(
        catalog_models(&scenario.gw)
            .await?
            .iter()
            .any(|row| row["model_ref"] == NEXT && row["display_name"] == "E2E Repaired")
    );
    scenario.finish().await
}

fn newer_catalog() -> Result<(Vec<u8>, Vec<Value>), HarnessError> {
    let mut catalog: Value = serde_json::from_slice(BUILT_IN)?;
    catalog["updated_at"] = json!("2099-01-01T00:00:00Z");
    let qwen = catalog["providers"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|entry| entry["provider_id"] == "qwen")
        .unwrap();
    qwen["presets"]["routine"]["model"] = json!(NEXT);
    let rows = catalog["models"].as_array_mut().unwrap();
    let image_row = rows
        .iter_mut()
        .find(|row| {
            row["provider_id"] == "openai" && row["image_output"]["endpoint"] == "openai_images"
        })
        .unwrap();
    let mut fallback = vec![image_row.clone()];
    let image_output = image_row["image_output"].clone();
    image_row["image_output"]["sizes"][0] = json!("1024 x1024");
    let routine = routine_model("qwen");
    let mut next = rows
        .iter()
        .find(|row| row["model_ref"] == routine)
        .unwrap()
        .clone();
    next["model_id"] = json!("e2e-next");
    next["model_ref"] = json!(NEXT);
    next["display_name"] = json!("E2E Next");
    next["api_base_url"] = json!("http://127.0.0.1:9");
    let mut other = rows.iter_mut().filter(|row| {
        row["provider_id"] == "qwen"
            && row["model_ref"] != routine
            && row["runtime_supported"] == true
    });
    for (field, value, label) in [
        ("requires", json!(1_000_000), "Too new"),
        ("context_window_tokens", json!("broken"), "Broken"),
        ("image_output", image_output, "Wrong image endpoint"),
    ] {
        let row = other.next().unwrap();
        fallback.push(row.clone());
        row[field] = value;
        row["display_name"] = json!(label);
    }
    rows.push(next);
    Ok((serde_json::to_vec(&catalog)?, fallback))
}

async fn catalog_models(gateway: &Gateway) -> Result<Vec<Value>, HarnessError> {
    let response = gateway.get("/model-catalog").await?;
    assert_eq!(response.status, 200, "{}", response.text);
    Ok(response.data()["models"].as_array().unwrap().clone())
}

async fn wait_for<T, F: Future<Output = Result<Option<T>, HarnessError>>>(
    mut read: impl FnMut() -> F,
) -> Result<T, HarnessError> {
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if let Some(value) = read().await? {
                return Ok(value);
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    })
    .await
    .expect("catalog condition did not arrive")
}
