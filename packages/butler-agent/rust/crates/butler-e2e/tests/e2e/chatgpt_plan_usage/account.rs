//! Account changes discard prior-account estimates and confirmed plan limits.
use super::*;
use axum::{Json, Router, extract::State, http::StatusCode, response::IntoResponse, routing::post};
use butler_e2e::e2e::{
    events::LiveEvents,
    fixtures,
    gateway::turn_state,
    scenario::{Scenario, Setup},
};
use serde_json::Value;
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};

async fn limited(State(state): State<Arc<Mutex<Option<i64>>>>) -> axum::response::Response {
    let Some(reset) = *state.lock().unwrap() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error":{"message":"not limited"}})),
        )
            .into_response();
    };
    (
        StatusCode::TOO_MANY_REQUESTS,
        [
            ("x-ratelimit-reset", (reset / 1_000).to_string()),
            ("x-codex-primary-used-percent", "100".into()),
            ("x-codex-primary-window-minutes", "300".into()),
        ],
        Json(json!({"error":{"code":"subscription_sharing_usage_limit_exceeded"}})),
    )
        .into_response()
}

#[tokio::test]
async fn plan_limit_updates_and_account_changes_clear_saved_quota() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let authority = FakeChatGptAuthority::start().await?;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let base = format!("http://{}/v1", listener.local_addr()?);
    let reset = ((chrono::Utc::now().timestamp_millis() / 1_000) + 3_600) * 1_000;
    let state = Arc::new(Mutex::new(Some(reset)));
    let router = Router::new()
        .route("/v1/responses", post(limited))
        .route_layer(axum::middleware::from_fn(
            butler_e2e::e2e::chatgpt_wire::validate,
        ))
        .with_state(state.clone());
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let setup = Setup::new("SIWC-account-quota")?
        .without_credential()
        .env("BUTLER_CHATGPT_AUTH_ISSUER", &authority.issuer)
        .env("BUTLER_CHATGPT_API_BASE_URL", base);
    fixtures::stub_chatgpt_auth(&setup.sandbox.data, &authority)?;
    let s = setup.start().await?;
    s.gw.patch(
        "/sessions/general",
        json!({"title":"Plan quota verification"}),
    )
    .await?;
    let live = LiveEvents::subscribe(&s.gw, 0).await?;
    let path = s.sandbox.data.join("metrics/provider-quota.json");
    fail_turn(&s).await?;
    let first = persisted(&path, Some(reset)).await?;
    let modified = std::fs::metadata(&path)?.modified()?;
    fail_turn(&s).await?;
    assert_eq!(
        std::fs::read(&path)?,
        first,
        "identical limit does not rewrite quota"
    );
    assert_eq!(std::fs::metadata(&path)?.modified()?, modified);
    *state.lock().unwrap() = Some(reset + 3_600_000);
    fail_turn(&s).await?;
    persisted(&path, Some(reset + 3_600_000)).await?;
    live.wait_for(Duration::from_secs(10), |event| {
        event["type"] == "provider_quota_updated"
            && event["payload"]["remaining"]["planUsage"]["resetsAt"]
                .as_str()
                .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
                .is_some_and(|at| at.timestamp_millis() == reset + 3_600_000)
    })
    .await?;
    *state.lock().unwrap() = None;
    let flow = start(&s, json!({"kind":"new_account"})).await?;
    authority.browser(&flow).await?;
    assert_eq!(settle(&s, &flow).await?["status"], "completed");
    persisted(&path, None).await?;
    assert_clear(&s).await?;
    *state.lock().unwrap() = Some(reset + 3_600_000);
    fail_turn(&s).await?;
    persisted(&path, Some(reset + 3_600_000)).await?;
    *state.lock().unwrap() = None;
    let result =
        s.gw.post("/setup/chatgpt-account/sign-out", json!({}))
            .await?;
    assert_eq!(result.data()["revoked"], true);
    let cleared = persisted(&path, None).await?;
    assert_clear(&s).await?;
    let modified = std::fs::metadata(&path)?.modified()?;
    let flow = start(&s, json!({})).await?;
    authority.browser(&flow).await?;
    assert_eq!(settle(&s, &flow).await?["status"], "completed");
    assert_eq!(
        std::fs::read(&path)?,
        cleared,
        "empty account clear has no write"
    );
    assert_eq!(std::fs::metadata(&path)?.modified()?, modified);
    s.finish().await?;
    server.abort();
    Ok(())
}

async fn fail_turn(s: &Scenario) -> Result<(), HarnessError> {
    let (_, turn) = s.turn("general", "continue my conversation").await?;
    assert_eq!(turn_state(&turn), "failed");
    assert!(turn.to_string().contains("provider_quota_exhausted"));
    Ok(())
}
async fn assert_clear(s: &Scenario) -> Result<(), HarnessError> {
    let view = s.gw.get("/provider-quota?provider_id=openai").await?;
    assert_eq!(view.data()["windows"], json!([]));
    assert_ne!(view.data()["planUsage"]["state"], "limit_reached");
    Ok(())
}
async fn persisted(path: &Path, reset: Option<i64>) -> Result<Vec<u8>, HarnessError> {
    let deadline = SystemTime::now() + Duration::from_secs(10);
    loop {
        if let Ok(bytes) = std::fs::read(path) {
            let value: Value = serde_json::from_slice(&bytes)?;
            let limits = &value["plan_limit"];
            let matches = match reset {
                Some(at) => {
                    limits["openai"]["resets_at_ms"] == at
                        && value["providers"]["openai"].is_object()
                }
                None => {
                    limits.as_object().is_some_and(serde_json::Map::is_empty)
                        && value["providers"]
                            .as_object()
                            .is_some_and(serde_json::Map::is_empty)
                }
            };
            if matches {
                return Ok(bytes);
            }
        }
        if SystemTime::now() > deadline {
            return Err(HarnessError("quota transition was not persisted".into()));
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A Codex reply: 429 while limited, else one finished message.
async fn codex_reply(State(limit): State<Arc<Mutex<Option<i64>>>>) -> axum::response::Response {
    if let Some(reset) = *limit.lock().unwrap() {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({"error":{"type":"usage_limit_reached","resets_at":reset}})),
        )
            .into_response();
    }
    let completed = json!({"type":"response.completed","response":{"id":"codex-round",
        "status":"completed","model":"gpt-6-astra","output":[{"type":"message","role":"assistant",
        "content":[{"type":"output_text","text":"ready"}]}]}});
    (
        [("content-type", "text/event-stream")],
        format!("data: {completed}\n\n"),
    )
        .into_response()
}

#[tokio::test]
async fn cdx_usage_limit_leaves_the_official_reading() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let authority = FakeChatGptAuthority::start().await?;
    let official = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let official_base = format!("http://{}/v1", official.local_addr()?);
    let codex = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let codex_base = format!("http://{}", codex.local_addr()?);
    let now = chrono::Utc::now().timestamp();
    let reset = (now + 3_600) * 1_000;
    let router = Router::new()
        .route("/v1/responses", post(limited))
        .with_state(Arc::new(Mutex::new(Some(reset))));
    let official = tokio::spawn(async move {
        let _ = axum::serve(official, router).await;
    });
    let codex_limit = Arc::new(Mutex::new(Some(now + 7_200)));
    let router = Router::new()
        .route("/responses", post(codex_reply))
        .with_state(codex_limit.clone());
    let codex = tokio::spawn(async move {
        let _ = axum::serve(codex, router).await;
    });
    let setup = Setup::new("CDX-usage-limit")?
        .without_credential()
        .env("BUTLER_CHATGPT_AUTH_ISSUER", &authority.issuer)
        .env("BUTLER_CHATGPT_CODEX_OAUTH_PORT", "0")
        .env("BUTLER_CHATGPT_API_BASE_URL", official_base)
        .env("BUTLER_CHATGPT_CODEX_API_BASE_URL", codex_base);
    fixtures::stub_chatgpt_auth(&setup.sandbox.data, &authority)?;
    let s = setup.start().await?;
    let flow = start(&s, json!({"kind":"codex"})).await?;
    authority.browser(&flow).await?;
    assert_eq!(settle(&s, &flow).await?["status"], "completed");
    super::register_plan_model(&s).await?;
    let registered =
        s.gw.post(
            "/model-catalog/registered-models",
            json!({"provider_id":"openai","model_id":"gpt-6-astra","auth_type":"chatgpt_codex"}),
        )
        .await?;
    assert!(registered.status < 300, "{}", registered.text);
    s.gw.patch(
        "/sessions/general",
        json!({"title":"Usage limit verification"}),
    )
    .await?;
    fail_turn(&s).await?;
    persisted(
        &s.sandbox.data.join("metrics/provider-quota.json"),
        Some(reset),
    )
    .await?;
    let before = reading(&s).await?;
    assert_eq!(before["planUsage"]["state"], "limit_reached");
    let chosen =
        s.gw.patch(
            "/sessions/general/controls",
            json!({"model":"openai/gpt-6-astra"}),
        )
        .await?;
    assert_eq!(chosen.status, 200, "{}", chosen.text);
    let (_, turn) = s.turn("general", "over the codex limit").await?;
    assert_eq!(turn_state(&turn), "failed");
    assert!(turn.to_string().contains("provider_rate_limited"), "{turn}");
    assert_eq!(reading(&s).await?, before);
    *codex_limit.lock().unwrap() = None;
    let (_, turn) = s.turn("general", "under the codex limit").await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    assert_eq!(reading(&s).await?, before);
    s.finish().await?;
    official.abort();
    codex.abort();
    Ok(())
}
/// The plan reading of `/provider-quota`: the limit and its windows.
async fn reading(s: &Scenario) -> Result<Value, HarnessError> {
    let view = s.gw.get("/provider-quota?provider_id=openai").await?;
    Ok(json!({"planUsage":view.data()["planUsage"], "windows":view.data()["windows"]}))
}
