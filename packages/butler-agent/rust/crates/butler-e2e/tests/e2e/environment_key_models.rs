//! When the picker falls back to top-level catalog models, a usable
//! environment key or installed, signed-in external CLI makes its provider's rows ready.
#![allow(clippy::unwrap_used, reason = "E2E assertions")]

use butler_e2e::e2e::{
    HarnessError,
    scenario::{Fixture, Setup},
};

#[tokio::test]
async fn environment_key_only_user_picks_its_provider_models() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let executable = std::env::current_exe()?;
    let missing_agy = executable.with_file_name("butler-e2e-missing-agy");
    let s = Setup::new("MODELS-ENV-KEY")?
        .fixture(Fixture::Empty)
        .env("OPENAI_API_KEY", "sk-e2e-environment-only")
        .env(
            "BUTLER_CLAUDE_BIN",
            butler_e2e::e2e::binary::fixture_binary("fake_claude")?.to_string_lossy(),
        )
        .env("BUTLER_AGY_BIN", missing_agy.to_string_lossy())
        .start()
        .await?;

    let reply = s.gw.get("/model-catalog").await?;
    assert_eq!(reply.status, 200);
    let catalog = reply.data();
    assert_eq!(catalog["registered_models"], serde_json::json!([]));

    let models = catalog["models"].as_array().unwrap();
    let mut openai = models.iter().filter(|model| {
        model["provider_id"] == "openai" && model["runtime_supported"].as_bool() == Some(true)
    });
    assert!(
        openai.clone().next().is_some(),
        "expected OpenAI runtime models"
    );
    assert!(
        openai.all(|model| model["availability"] == "ready"),
        "expected every OpenAI runtime model to be ready"
    );
    assert!(
        !models.iter().any(|model| {
            model["provider_id"] == "anthropic" && model["availability"] == "ready"
        })
    );
    assert!(models.iter().any(|model| {
        model["provider_id"] == "claude-subscription" && model["availability"] == "ready"
    }));
    // Claude Code runs every subscription alias with its native 1M window.
    assert!(
        models
            .iter()
            .filter(|model| model["provider_id"] == "claude-subscription")
            .all(|model| model["context_window_tokens"].as_f64() == Some(1_000_000.0))
    );
    assert!(
        models
            .iter()
            .filter(|model| model["provider_id"] == "agy")
            .all(|model| model["availability"] == "not_installed")
    );

    s.finish().await
}
