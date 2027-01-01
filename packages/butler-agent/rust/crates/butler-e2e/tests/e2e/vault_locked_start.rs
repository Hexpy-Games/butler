//! A product vault that cannot be opened: the agent still starts, chats with
//! what needs no saved key, and leaves the vault and the keys as they are.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]

use std::{fs, path::Path};

use butler_e2e::e2e::HarnessError;
use butler_e2e::e2e::fake_servers::{ChatBehavior, FakeServer, LOCAL_MODEL};
use butler_e2e::e2e::fixtures;
use butler_e2e::e2e::gateway::turn_state;
use butler_e2e::e2e::scenario::{Fixture, Scenario, Setup};
use serde_json::{Value, json};

const HOSTED: &str = "qwen/qwen3.8-max";
const OPEN: &str = "local/open";
const KEYED: &str = "local/keyed";
const UNAVAILABLE: &str = "credential_vault_unavailable";

/// A data folder whose secrets are in a vault nothing can open: one hosted
/// model with a saved key and two Custom models saved without one.
fn locked_data(
    data: &Path,
    hosted: &FakeServer,
    open: &FakeServer,
    keyed: &FakeServer,
) -> Result<[(&'static str, Vec<u8>); 3], HarnessError> {
    fixtures::onboarding_complete(data)?;
    fixtures::scheduler_ran_today(data, fixtures::FIXTURE_TIME)?;
    let auth = data.join("auth");
    fs::create_dir_all(&auth)?;
    let vault = [
        (
            "vault-migration.json",
            br#"{"format":1,"unlock":"sealed","items":0,"migrated_at":1}"#.to_vec(),
        ),
        ("vault.age", b"not a vault".to_vec()),
        ("vault-key.cred", b"not a sealed key".to_vec()),
    ];
    for (name, bytes) in &vault {
        fs::write(auth.join(name), bytes)?;
    }
    let credentials = json!({"credentials": [{
        "id": "qwen-e2e", "provider_id": "qwen", "auth_type": "api_key",
        "label": "qwen", "storage": "fallback_file", "masked_value": "sk-...6"
    }]});
    fs::write(
        auth.join("model-provider-credentials.json"),
        credentials.to_string(),
    )?;
    let local = |model_ref: &str, server: &FakeServer| {
        json!({
            "model_ref": model_ref, "model_id": LOCAL_MODEL, "display_name": model_ref,
            "platform": "ollama", "server_url": server.base_url,
            "context_window_tokens": 131_072
        })
    };
    let config = json!({"models": {
        "registered": [{
            "provider_id": "qwen", "model_id": "qwen3.8-max", "auth_type": "api_key",
            "credential_id": "qwen-e2e", "api_base_url": format!("{}/v1", hosted.base_url)
        }],
        "local": [local(OPEN, open), local(KEYED, keyed)]
    }});
    fs::write(data.join("butler.config.json"), config.to_string())?;
    Ok(vault)
}

/// The terminal turn of one message answered by `model`.
async fn turn_with(s: &Scenario, model: &str) -> Result<Value, HarnessError> {
    let chosen =
        s.gw.patch("/sessions/general/controls", json!({"model": model}))
            .await?;
    assert_eq!(chosen.status, 200, "{}", chosen.text);
    let (_, turn) = s.turn("general", "Reply with one word.").await?;
    Ok(turn)
}

fn assert_unavailable(turn: &Value) {
    assert_eq!(turn_state(turn), "failed", "{turn}");
    assert_eq!(turn["safe_error_code"], UNAVAILABLE, "{turn}");
}

/// Changing a Custom model is refused and saves nothing.
async fn assert_change_refused(
    s: &Scenario,
    data: &Path,
    server_url: &str,
) -> Result<(), HarnessError> {
    let config = data.join("butler.config.json");
    let models = || -> Result<Value, HarnessError> {
        Ok(serde_json::from_slice::<Value>(&fs::read(&config)?)?["models"].clone())
    };
    let before = models()?;
    let changed =
        s.gw.patch(
            "/model-catalog/local-models/local%2Fopen",
            json!({
                "provider_id": "local", "api_type": "openai_compatible", "platform": "ollama",
                "server_url": server_url, "model_id": LOCAL_MODEL,
                "display_name": "renamed", "context_window_tokens": 131_072
            }),
        )
        .await?;
    assert_eq!(
        changed.body["error"]["code"], "local_model_update_failed",
        "{}",
        changed.text
    );
    assert!(
        changed.text.contains("credentials could not be read"),
        "{}",
        changed.text
    );
    assert_eq!(models()?, before);
    Ok(())
}

#[tokio::test]
async fn locked_vault_does_not_stop_the_agent() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let hosted = FakeServer::local_models(ChatBehavior::default()).await?;
    let open = FakeServer::local_models(ChatBehavior::default()).await?;
    let keyed = FakeServer::local_models(ChatBehavior {
        // synthetic: a server behind a key, in OpenAI's error shape.
        refuse_keyless: Some(json!({"error": {
            "message": "Missing API key.", "type": "invalid_request_error"}})),
        ..ChatBehavior::default()
    })
    .await?;
    let setup = Setup::new("VAULT-LOCKED-START")?.fixture(Fixture::Empty);
    let data = setup.sandbox.data.clone();
    let vault_files = locked_data(&data, &hosted, &open, &keyed)?;

    // 1. The agent starts and shows its settings.
    let s = setup.start().await?;
    let vault = s.gw.get("/setup/butler-vault").await?;
    assert_eq!(vault.data()["state"], "locked", "{}", vault.text);
    let settings = s.gw.get("/settings").await?;
    assert_eq!(settings.status, 200, "{}", settings.text);
    let catalog = s.gw.get("/model-catalog").await?;
    assert_eq!(catalog.status, 200, "{}", catalog.text);
    let registered = catalog.data()["registered_models"]
        .as_array()
        .unwrap()
        .clone();
    for model in [HOSTED, OPEN, KEYED] {
        assert!(
            registered.iter().any(|row| row["model_ref"] == model),
            "{model} is missing: {}",
            catalog.text
        );
    }

    // 2. A hosted model needs its saved key.
    assert_unavailable(&turn_with(&s, HOSTED).await?);
    assert!(hosted.seen().is_empty(), "{:?}", hosted.seen());

    // 3. A Custom model saved without a key answers.
    let turn = turn_with(&s, OPEN).await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    assert_ne!(open.chat_requests(), [] as [Value; 0]);
    assert!(
        open.seen()
            .iter()
            .all(|seen| !seen.headers.contains_key("authorization")),
        "a credential was sent"
    );

    // 4. A Custom model whose server asks for a key says why it failed.
    assert_unavailable(&turn_with(&s, KEYED).await?);

    // 5. Nothing is saved over keys that could not be read.
    assert_change_refused(&s, &data, &open.base_url).await?;

    // 6. The vault is as it was.
    for (name, bytes) in &vault_files {
        assert_eq!(&fs::read(data.join("auth").join(name))?, bytes, "{name}");
    }
    s.finish().await
}
