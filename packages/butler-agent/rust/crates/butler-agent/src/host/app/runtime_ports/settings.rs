//! One replaceable App facts snapshot from the real model configuration owner.

use parking_lot::RwLock;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;

use butler_gateway::gateway::{
    AppModelFallbackFacts, AppModelMetadata, AppRoutinePreset, AppSettingsFacts,
    AppSettingsFactsProvider, GatewayApplicationError,
};
use butler_memory::profile::ProfileService;
use butler_models::models::{
    ModelCatalogSnapshot, ModelConfiguration, ModelProviderMetadata,
    ReasoningEffort as ModelReasoningEffort,
};
use butler_turn::btcc::ReasoningEffort as BtccReasoningEffort;

pub(crate) struct AppSettingsFactsAdapter {
    configuration: Arc<ModelConfiguration>,
    profile: Arc<ProfileService>,
    data_root: PathBuf,
    server_url: Option<String>,
    bridge_mode: String,
    app_version: Option<String>,
    current: Arc<RwLock<Arc<AppSettingsFacts>>>,
}

impl AppSettingsFactsAdapter {
    pub(crate) async fn open(
        configuration: Arc<ModelConfiguration>,
        profile: Arc<ProfileService>,
        data_root: PathBuf,
        server_url: Option<String>,
        bridge_mode: String,
        app_version: Option<String>,
    ) -> Result<Self, GatewayApplicationError> {
        let current = load(
            &configuration,
            &profile,
            &data_root,
            server_url.as_deref(),
            &bridge_mode,
            app_version.as_deref(),
        )
        .await?;
        Ok(Self {
            configuration,
            profile,
            data_root,
            server_url,
            bridge_mode,
            app_version,
            current: Arc::new(RwLock::new(current)),
        })
    }

    /// Call after a successful config/model mutation; readers keep their
    /// immutable per-request snapshot while the new facts replace it.
    pub(crate) async fn refresh(&self) -> Result<(), GatewayApplicationError> {
        let next = load(
            &self.configuration,
            &self.profile,
            &self.data_root,
            self.server_url.as_deref(),
            &self.bridge_mode,
            self.app_version.as_deref(),
        )
        .await?;
        *self.current.write() = next;
        Ok(())
    }
}

impl AppSettingsFactsProvider for AppSettingsFactsAdapter {
    fn snapshot(&self) -> Result<Arc<AppSettingsFacts>, GatewayApplicationError> {
        Ok(self.current.read().clone())
    }

    fn refresh(&self) -> butler_gateway::gateway::ApplicationFuture<()> {
        let this = self.clone_for_refresh();
        Box::pin(async move { this.refresh().await })
    }
}

impl AppSettingsFactsAdapter {
    fn clone_for_refresh(&self) -> Self {
        Self {
            configuration: self.configuration.clone(),
            profile: self.profile.clone(),
            data_root: self.data_root.clone(),
            server_url: self.server_url.clone(),
            bridge_mode: self.bridge_mode.clone(),
            app_version: self.app_version.clone(),
            current: self.current.clone(),
        }
    }
}

async fn load(
    configuration: &ModelConfiguration,
    profile: &ProfileService,
    data_root: &std::path::Path,
    server_url: Option<&str>,
    bridge_mode: &str,
    app_version: Option<&str>,
) -> Result<Arc<AppSettingsFacts>, GatewayApplicationError> {
    let read = configuration
        .read()
        .await
        .map_err(GatewayApplicationError::internal_from)?;
    let catalog = read.catalog.view();
    let config_default_model = read
        .config
        .pointer("/system/butlerModel")
        .and_then(nonempty)
        .or_else(|| {
            read.config
                .pointer("/system/defaultModel")
                .and_then(nonempty)
        })
        .map(str::to_owned);
    let config_model_fallback = model_fallback(&read.config);
    let extractor = profile
        .read_extractor_model()
        .await
        .map_err(GatewayApplicationError::internal_from)?;
    let private_environment =
        butler_core::configuration::read_private_environment(&data_root.join(".env"))
            .map_err(GatewayApplicationError::internal_from)?;
    let web_search = read.config.get("webSearch").unwrap_or(&Value::Null);
    let planning = web_search.get("planning").unwrap_or(&Value::Null);
    let model_display_names =
        display_names(catalog.models.iter().chain(&catalog.registered_models));
    let native_settings = serde_json::json!({
        "model_display_names": model_display_names,
        "browsing_auto": read.catalog.browsing_auto(),
        "routine_default": {"model": catalog.default_model_ref, "effort": catalog.default_reasoning_effort},
        "update_previews": butler_runtime::operations::effective_update_previews(
            read.config.pointer("/update/previews").and_then(Value::as_bool), app_version),
        "bridge_mode": bridge_mode,
        "server_url": server_url,
        "config_user": {
            "language": read.config.pointer("/user/language"),
            "timezone": read.config.pointer("/user/timezone"),
        },
        "local_timezone": local_timezone(),
        "web_search": {
            "provider": web_search.get("provider"),
            "reader_backend": butler_core::configuration::web_reader_backend(web_search),
            "planning_enabled": planning.get("enabled"),
            "planning_mode": planning.get("mode"),
            "planning_default_depth": planning.get("defaultDepth"),
        },
        "web_search_credentials": web_search_credentials(&private_environment),
        "proactive_settings": proactive_settings(&read.config),
        "consolidation": {
            "time_of_day": read.config.pointer("/cognition/consolidationCycle/timeOfDay").and_then(Value::as_str).unwrap_or("04:00"),
            "model": extractor.configured_model,
            "reasoning_effort": extractor.reasoning_effort,
            "effective_model": extractor.effective_model,
            "uses_butler_model": extractor.uses_butler_model,
        }
    });
    Ok(Arc::new(AppSettingsFacts {
        registered_models: models(&catalog.registered_models),
        known_models: models(&catalog.models),
        config_default_model,
        config_model_fallback,
        catalog_generation: catalog.generation.clone(),
        native_settings,
        routine_presets: routine_presets(&read.catalog),
    }))
}

fn proactive_settings(config: &Value) -> Value {
    serde_json::json!({
        "proactive_level": config.pointer("/proactive/level"),
        "proactive_research_enabled": config.pointer("/proactive/research/enabled"),
        "proactive_research_browser": config.pointer("/proactive/research/browser"),
        "quiet_hours_start": config.pointer("/proactive/quietHours/start"),
        "quiet_hours_end": config.pointer("/proactive/quietHours/end"),
    })
}

fn display_names<'a>(
    source: impl Iterator<Item = &'a ModelProviderMetadata>,
) -> serde_json::Map<String, Value> {
    source
        .flat_map(|model| {
            let display = serde_json::json!(model.display_name);
            std::iter::once(model.model_ref.clone())
                .chain(model.aliases.iter().flatten().cloned())
                .map(move |id| (id, display.clone()))
        })
        .collect()
}

fn models(source: &[ModelProviderMetadata]) -> Arc<[AppModelMetadata]> {
    source.iter().map(model).collect::<Vec<_>>().into()
}

/// The routine preset of every catalog provider that has one.
fn routine_presets(catalog: &ModelCatalogSnapshot) -> Arc<[AppRoutinePreset]> {
    catalog
        .view()
        .providers
        .iter()
        .filter_map(|provider| {
            let preset = catalog.routine_preset(&provider.provider_id)?;
            Some(AppRoutinePreset {
                provider_id: provider.provider_id.clone(),
                model_ref: preset.model,
                reasoning_effort: reasoning_effort(preset.effort),
            })
        })
        .collect::<Vec<_>>()
        .into()
}

fn local_timezone() -> String {
    if let Ok(value) = std::env::var("TZ") {
        let value = value.trim_start_matches(':').trim();
        if !value.is_empty() && !value.starts_with('/') {
            return value.to_owned();
        }
    }
    if let Ok(butler_platform::instance::SystemTimeZone::Named(name)) =
        butler_platform::instance::system_time_zone()
    {
        return name;
    }
    std::fs::read_link("/etc/localtime")
        .ok()
        .and_then(|path| {
            let text = path.to_string_lossy();
            text.split("/zoneinfo/").nth(1).map(str::to_owned)
        })
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "UTC".into())
}

fn web_search_credentials(
    private_environment: &std::collections::HashMap<String, String>,
) -> Value {
    let keys = [
        (
            "brave",
            "BUTLER_BRAVE_SEARCH_API_KEY",
            &["BUTLER_BRAVE_SEARCH_API_KEY", "BRAVE_SEARCH_API_KEY"][..],
        ),
        (
            "tavily",
            "BUTLER_TAVILY_API_KEY",
            &["BUTLER_TAVILY_API_KEY", "TAVILY_API_KEY"][..],
        ),
        (
            "openai-web-search",
            "OPENAI_API_KEY",
            &["OPENAI_API_KEY"][..],
        ),
    ];
    let mut values = serde_json::Map::new();
    for (provider, primary, accepted) in keys {
        let configured = !(butler_models::models::sealed::is_enabled()
            && primary == "OPENAI_API_KEY")
            && accepted.iter().any(|name| {
                std::env::var(name).is_ok_and(|value| !value.trim().is_empty())
                    || private_environment
                        .get(*name)
                        .is_some_and(|value| !value.trim().is_empty())
            });
        values.insert(
            provider.into(),
            serde_json::json!({"configured":configured,"env_var":primary}),
        );
    }
    Value::Object(values)
}

fn nonempty(value: &Value) -> Option<&str> {
    value
        .as_str()
        .map(butler_core::public_text::trim_js_whitespace)
        .filter(|value| !value.is_empty())
}

fn model(source: &ModelProviderMetadata) -> AppModelMetadata {
    AppModelMetadata {
        provider_id: source.provider_id.clone(),
        provider_family_id: source.provider_family_id.clone(),
        model_id: source.model_id.clone(),
        model_ref: source.model_ref.clone(),
        context_window_tokens: source
            .context_window_tokens
            .filter(|value| value.is_finite() && *value > 0.0)
            .map(|value| butler_core::json::saturating_u64(value.trunc())),
        aliases: source.aliases.clone().unwrap_or_default().into(),
        runtime_supported: source.runtime_supported,
        registered: source.registered == Some(true),
        // Like the source, only an explicit `enabled: false` disables a model.
        enabled: source.enabled != Some(false),
        reasoning_efforts: source
            .reasoning_efforts
            .iter()
            .copied()
            .map(reasoning_effort)
            .collect::<Vec<_>>()
            .into(),
        default_reasoning_effort: reasoning_effort(source.default_reasoning_effort),
    }
}

pub(super) fn reasoning_effort(source: ModelReasoningEffort) -> BtccReasoningEffort {
    match source {
        ModelReasoningEffort::Default => BtccReasoningEffort::Default,
        ModelReasoningEffort::None => BtccReasoningEffort::None,
        ModelReasoningEffort::Minimal => BtccReasoningEffort::Minimal,
        ModelReasoningEffort::Low => BtccReasoningEffort::Low,
        ModelReasoningEffort::Medium => BtccReasoningEffort::Medium,
        ModelReasoningEffort::High => BtccReasoningEffort::High,
        ModelReasoningEffort::Xhigh => BtccReasoningEffort::Xhigh,
        ModelReasoningEffort::Max => BtccReasoningEffort::Max,
    }
}

fn model_fallback(config: &Value) -> AppModelFallbackFacts {
    let fallback = config.pointer("/user/modelFallback");
    AppModelFallbackFacts {
        enabled: fallback
            .and_then(|value| value.get("enabled"))
            .and_then(Value::as_bool)
            == Some(true),
        models: fallback
            .and_then(|value| value.get("models"))
            .and_then(Value::as_array)
            .map(|array| {
                array
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
            .into(),
    }
}
