//! Set up scenarios and register loopback local models.
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "E2E helpers shared by several test binaries; test assertions"
)]

use butler_e2e::e2e::HarnessError;
use butler_e2e::e2e::agent::free_port;
use butler_e2e::e2e::fake_servers::{FakeServer, LOCAL_MODEL};
use butler_e2e::e2e::fixtures;
use butler_e2e::e2e::scenario::{Fixture, Scenario, Setup};
use serde_json::{Value, json};

/// A fresh install that finds `ollama` (and no LM Studio: its address is a
/// closed port), with first-conversation onboarding already done.
pub(crate) async fn with_local_server(
    id: &str,
    ollama: &FakeServer,
) -> Result<Scenario, HarnessError> {
    with_local_server_env(id, ollama, &[]).await
}

/// [`with_local_server`] with extra agent environment variables.
pub(crate) async fn with_local_server_env(
    id: &str,
    ollama: &FakeServer,
    env: &[(&str, &str)],
) -> Result<Scenario, HarnessError> {
    let closed = format!("http://127.0.0.1:{}", free_port()?);
    let setup = env
        .iter()
        .fold(Setup::new(id)?, |setup, (key, value)| {
            setup.env(key, *value)
        })
        .fixture(Fixture::Empty)
        .env("BUTLER_OLLAMA_BASE_URL", ollama.base_url.clone())
        .env("BUTLER_LM_STUDIO_BASE_URL", closed);
    fixtures::onboarding_complete(&setup.sandbox.data)?;
    fixtures::scheduler_ran_today(&setup.sandbox.data, fixtures::FIXTURE_TIME)?;
    setup.start().await
}

/// Registers the server's model as setup does and makes it the default.
pub(crate) async fn use_local_model(
    s: &Scenario,
    server_url: &str,
) -> Result<String, HarnessError> {
    let reply =
        s.gw.post(
            "/model-catalog/local-models",
            json!({
                "provider_id": "local", "api_type": "openai_compatible", "platform": "ollama",
                "server_url": server_url, "model_id": LOCAL_MODEL, "display_name": LOCAL_MODEL,
                "api_key": "e2e-custom-private-placeholder",
                "context_window_tokens": 131_072, "source": "discovered"
            }),
        )
        .await?;
    assert_eq!(reply.status, 201, "{}", reply.text);
    for path in ["butler.config.json", "auth/custom-model-credentials.json"] {
        assert_eq!(
            butler_platform::secure_fs::is_owner_only(&std::fs::metadata(
                s.sandbox.data.join(path)
            )?),
            butler_platform::secure_fs::OWNER_ONLY.then_some(true),
            "{path}"
        );
    }
    let model = &reply.data()["model"];
    assert_eq!(
        model["reasoning_efforts"],
        json!([
            "default", "none", "minimal", "low", "medium", "high", "xhigh", "max"
        ])
    );
    assert_eq!(model["default_reasoning_effort"], "default");
    let model_ref = model["model_ref"].as_str().unwrap().to_owned();
    let settings =
        s.gw.patch(
            "/settings",
            json!({"model": model_ref, "access_mode": "full_access"}),
        )
        .await?;
    assert_eq!(settings.status, 200, "{}", settings.text);
    Ok(model_ref)
}

pub(crate) fn is_extraction(request: &Value) -> bool {
    request["response_format"]["json_schema"]["name"] == "memory_meaning_v4"
}

pub(crate) async fn requests_after_extraction(
    server: &butler_e2e::e2e::fake_servers::FakeServer,
) -> Vec<Value> {
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        loop {
            let requests = server.chat_requests();
            if requests.iter().any(is_extraction) {
                return requests;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("completed turn did not start semantic extraction")
}
