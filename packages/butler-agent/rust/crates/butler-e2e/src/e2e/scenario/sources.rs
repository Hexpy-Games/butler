//! Where a scenario's model traffic goes: the live provider, a recording
//! proxy in front of it, or the replay of a committed cassette.

use super::super::agent::Launch;
use super::super::cassette::{Cassette, Meta};
use super::super::config::{Credential, LiveProvider, ModelChoice, flag};
use super::super::fixtures;
use super::super::live;
use super::super::provider::Provider;
use super::super::sanitize::Placeholders;
use super::super::{HarnessError, harness_error};
use super::SANITIZATION;

/// A provider source plus the credential the agent runs with.
type SourceSetup = (Option<Provider>, ModelChoice, Option<(String, Credential)>);

/// The App clock fixtures assume. A shipped binary ignores `BUTLER_E2E_APP_NOW`
/// and runs on the real clock, so its fixtures are written for now.
pub(super) fn fixture_app_now(env: &[(String, String)]) -> String {
    if flag("BUTLER_E2E_WITHOUT_FIXTURES") {
        return chrono::Utc::now().to_rfc3339();
    }
    env.iter()
        .rev()
        .find(|(key, _)| key == "BUTLER_E2E_APP_NOW")
        .map(|(_, value)| value.clone())
        .unwrap_or_else(|| fixtures::FIXTURE_TIME.to_owned())
}

/// Live mode: the agent talks to the real provider directly.
pub(super) fn live_source(
    live_provider: &LiveProvider,
    model: Option<ModelChoice>,
    launch: &mut Launch,
) -> SourceSetup {
    if let Some(base) = &live_provider.base_url
        && let Some(key) = live_provider.base_url_env()
    {
        launch.set_env(key, base.clone());
    }
    let choice = model.unwrap_or_else(|| live_provider.choice.clone());
    let credential = live_provider
        .credential
        .clone()
        .map(|c| (live_provider.provider.clone(), c));
    (None, choice, credential)
}

/// Replay mode: cassette `name` served by the local provider. With
/// `_stub_data`, a subscription cassette gets the placeholder Codex
/// credential there.
pub(super) async fn replay_source(
    name: &str,
    placeholders: &Placeholders,
    launch: &mut Launch,
) -> Result<SourceSetup, HarnessError> {
    replay_loaded_cassette(Cassette::load(name)?, placeholders, launch).await
}

/// Replays an in-memory test stub through the same local provider as a cassette.
pub(super) async fn stub_source(
    cassette: Cassette,
    placeholders: &Placeholders,
    launch: &mut Launch,
) -> Result<SourceSetup, HarnessError> {
    replay_loaded_cassette(cassette, placeholders, launch).await
}

async fn replay_loaded_cassette(
    cassette: Cassette,
    placeholders: &Placeholders,
    launch: &mut Launch,
) -> Result<SourceSetup, HarnessError> {
    let choice = ModelChoice {
        model: cassette.meta.model.clone(),
        effort: cassette.meta.effort.clone(),
    };
    let provider_name = cassette.meta.provider.clone();
    let provider = Provider::replay(cassette, placeholders.clone()).await?;
    if let Some(key) = super::super::config::base_url_env(&provider_name) {
        let path = super::super::config::base_path(&provider_name);
        launch.set_env(key, format!("{}{path}", provider.base_url));
    }
    Ok((Some(provider), choice, None))
}

/// Load scenarios: a scripted provider on the subscription (Codex) wire.
pub(super) async fn synthetic_source(
    script: super::super::provider::Script,
    model: Option<ModelChoice>,
    launch: &mut Launch,
) -> Result<SourceSetup, HarnessError> {
    let choice = model.unwrap_or_else(|| ModelChoice {
        model: "openai/gpt-6-luna".into(),
        effort: Some("low".into()),
    });
    let provider = Provider::synthetic(script).await?;
    if let Some(key) = super::super::config::base_url_env("openai-subscription") {
        let path = super::super::config::base_path("openai-subscription");
        launch.set_env(key, format!("{}{path}", provider.base_url));
    }
    launch.set_env(
        "BUTLER_CHATGPT_LEGACY_API_BASE_URL",
        format!("{}/backend-api/codex", provider.base_url),
    );
    Ok((Some(provider), choice, None))
}

/// Record mode: a proxy that forwards cassette `name` to the live provider
/// and records it (`BUTLER_E2E_RECORD=1` or [`super::Setup::record_into`]).
/// With `extends`, requests the base cassette has a recording for are
/// replayed from it and only the new ones are recorded.
pub(super) async fn record_source(
    name: &str,
    model: Option<ModelChoice>,
    placeholders: &Placeholders,
    record_into: Option<std::path::PathBuf>,
    extends: Option<String>,
    launch: &mut Launch,
) -> Result<SourceSetup, HarnessError> {
    let live_provider = live::gate(&format!("record {name}"))?.ok_or_else(|| {
        harness_error("BUTLER_E2E_RECORD=1 needs BUTLER_E2E_TIER=live|all and credentials")
    })?;
    let choice = model.unwrap_or_else(|| live_provider.choice.clone());
    if choice.model != live_provider.choice.model {
        return Err(harness_error(format!(
            "live cassette recording uses the configured BUTLER_E2E_MODEL ({}), not {}",
            live_provider.choice.model, choice.model
        )));
    }
    let upstream = live_provider
        .base_url
        .clone()
        .or_else(|| live_provider.upstream_default().map(str::to_owned))
        .ok_or_else(|| harness_error("record mode: no upstream for provider"))?;
    let meta = Meta {
        scenario: name.to_owned(),
        provider: live_provider.provider.clone(),
        model: choice.model.clone(),
        effort: choice.effort.clone(),
        wire_shape: wire_shape(&live_provider.provider).into(),
        butler_git_sha: git_sha(),
        recorded_at: now_utc(),
        recorder: "butler-e2e record proxy".into(),
        sanitization: SANITIZATION.iter().map(|s| (*s).to_owned()).collect(),
        base: extends.clone(),
        ..Meta::default()
    };
    let base = extends.as_deref().map(Cassette::load).transpose()?;
    let provider =
        Provider::record(upstream, meta, placeholders.clone(), record_into, base).await?;
    if let Some(key) = live_provider.base_url_env() {
        let path = super::super::config::base_path(&live_provider.provider);
        launch.set_env(key, format!("{}{path}", provider.base_url));
    }
    let credential = live_provider
        .credential
        .clone()
        .map(|c| (live_provider.provider.clone(), c));
    Ok((Some(provider), choice, credential))
}

/// Points the agent at `credential` through the product's own variables.
/// Another provider's API key never becomes `OPENAI_API_KEY`, whatever
/// model the scenario selects.
pub(super) fn apply_credential(
    launch: &mut Launch,
    provider: &str,
    credential: &Credential,
    choice: &ModelChoice,
) {
    match credential {
        Credential::ChatGptAuthDir(path) => {
            launch.set_env("BUTLER_CHATGPT_AUTH_DIR", path.display().to_string());
        }
        Credential::ApiKey { env_var } => {
            if provider == "openai"
                && choice.provider() == "openai"
                && let Some(value) = super::super::config::nonempty(env_var)
            {
                launch.set_env("OPENAI_API_KEY", value);
            }
        }
    }
}

fn wire_shape(provider: &str) -> &'static str {
    match provider {
        "openai-subscription" | "openai" => "openai_responses",
        "anthropic" => "anthropic_messages",
        "google" => "gemini_generate_content",
        _ => "openai_chat_completions",
    }
}

fn git_sha() -> String {
    std::process::Command::new("git")
        .args(["rev-parse", "--short=12", "HEAD"])
        .current_dir(crate::e2e::binary::workspace_root())
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_default()
}

fn now_utc() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// An owned fake authority for stub inference, including registration rotation.
pub(super) async fn stub_authority(
    launch: &mut Launch,
    data: &std::path::Path,
    enabled: bool,
) -> Result<Option<super::super::fake_chatgpt::FakeChatGptAuthority>, HarnessError> {
    if !enabled {
        return Ok(None);
    }
    let authority = super::super::fake_chatgpt::FakeChatGptAuthority::start().await?;
    super::super::fixtures::stub_chatgpt_auth(data, &authority)?;
    launch.set_env("BUTLER_CHATGPT_AUTH_ISSUER", &authority.issuer);
    Ok(Some(authority))
}
