use serde_json::{Value, json};

use super::*;
use butler_core::locale::LocaleCollation;

fn input(registered_models: Vec<ModelProviderMetadata>) -> ModelCatalogSnapshotInput {
    ModelCatalogSnapshotInput {
        configured_local: Vec::new(),
        extra_models: Vec::new(),
        registered_models,
        credential_views: Vec::new(),
        default_model_ref: Some(LEGACY_DEFAULT_MODEL.into()),
        generated_at: "2026-09-14T00:00:00.000Z".into(),
    }
}

fn baseline(catalog: &ModelCatalog) -> ModelCatalogSnapshot {
    catalog
        .snapshot(input(Vec::new()), &LocaleCollation::new("en-US").unwrap())
        .unwrap()
}

#[test]
fn local_metadata_and_provider_family_preserve_source_rules() {
    let raw = json!({"model_id":"qwen3.8-local.gguf","display_name":"  Qwen Local  ","server_url":"localhost:8080/",
        "context_window_tokens":32768,"max_output_tokens":4096,"reasoning_budget_ratio":0.25,"platform":"llama_cpp","source":"manual"});
    let config = normalize_local_model_config(&raw, "2026-09-14T00:00:00.000Z").unwrap();
    let metadata = ModelProviderMetadata::from(&config);
    assert_eq!(metadata.model_ref, "local/qwen3.8-local.gguf");
    assert_eq!(
        metadata.reasoning_efforts,
        vec![
            ReasoningEffort::Default,
            ReasoningEffort::None,
            ReasoningEffort::Low,
            ReasoningEffort::Medium,
            ReasoningEffort::Xhigh
        ]
    );
    assert_eq!(metadata.default_reasoning_effort, ReasoningEffort::Default);
    assert_eq!(metadata.local_reasoning_budget_ratio, None);
    let unicode = json!({"model_id":"unicode","server_url":"https://bücher.example:443/a b/?x=1#z",
        "context_window_tokens":16384});
    let normalized = normalize_local_model_config(&unicode, "now").unwrap();
    let metadata = ModelProviderMetadata::from(&normalized);
    assert_eq!(
        metadata.reasoning_efforts,
        vec![
            ReasoningEffort::Default,
            ReasoningEffort::None,
            ReasoningEffort::Minimal,
            ReasoningEffort::Low,
            ReasoningEffort::Medium,
            ReasoningEffort::High,
            ReasoningEffort::Xhigh,
            ReasoningEffort::Max
        ]
    );
    assert_eq!(metadata.default_reasoning_effort, ReasoningEffort::Default);
    assert_eq!(normalized.server_url, "https://xn--bcher-kva.example/a%20b");
    // An explicit API path is kept verbatim; only a bare host defaults to /v1.
    assert_eq!(
        normalized.api_base_url,
        "https://xn--bcher-kva.example/a%20b"
    );
    let bare =
        json!({"model_id":"bare","server_url":"localhost:8080/","context_window_tokens":16384});
    assert_eq!(
        normalize_local_model_config(&bare, "now")
            .unwrap()
            .api_base_url,
        "http://localhost:8080/v1"
    );
    let credentialed = json!({"model_id":"bad","server_url":"https://u:p@example.com/v1",
        "context_window_tokens":16384});
    assert!(normalize_local_model_config(&credentialed, "now").is_none());

    let catalog = ModelCatalog::new().unwrap();
    let snapshot = baseline(&catalog);
    let zai = snapshot.find_model_metadata(Some("zai/glm-5.3")).unwrap();
    let api = snapshot
        .find_model_metadata(Some("zai-api/glm-5.3"))
        .unwrap();
    assert_eq!(model_identity_key(&zai), model_identity_key(&api));
}

#[test]
fn supplied_registered_config_normalizes_without_secrets_or_io() {
    let catalog = ModelCatalog::new().unwrap();
    let snapshot = baseline(&catalog);
    let raw: Value = json!({"provider_id":"openai","model_id":"gpt-5.5","display_name":" My model ",
        "auth_type":"api_key","credential_id":" cred_1 ","api_base_url":"HTTPS://API.EXAMPLE.COM:443/v1/?secret=no#x"});
    let normalized =
        normalize_registered_hosted_model(&raw, &snapshot, "2026-09-14T00:00:00.000Z").unwrap();
    assert_eq!(normalized.credential_id.as_deref(), Some("cred_1"));
    assert_eq!(
        normalized.api_base_url.as_deref(),
        Some("https://api.example.com/v1")
    );
    assert!(
        !serde_json::to_string(&normalized)
            .unwrap()
            .contains("secret")
    );
    let null_id = json!({"provider_id":"openai","model_id":null,"model_ref":"openai/gpt-5.5",
        "auth_type":"api_key","credential_id":"cred_1"});
    assert_eq!(
        normalize_registered_hosted_model(&null_id, &snapshot, "now")
            .unwrap()
            .model_ref,
        "openai/gpt-5.5"
    );
    let unicode = Value::String("HTTPS://BÜCHER.example:443/a b/?x=1#z".into());
    assert_eq!(
        normalize_hosted_api_base_url(Some(&unicode)).as_deref(),
        Some("https://xn--bcher-kva.example/a%20b")
    );
    let credentials = Value::String("https://u:p@EXAMPLE.com:443/v1/".into());
    assert_eq!(
        normalize_hosted_api_base_url(Some(&credentials)).as_deref(),
        Some("https://u:p@example.com/v1")
    );

    let astral = format!("{}{}", "😀".repeat(30), "a".repeat(30));
    let raw = json!({"provider_id":"openai","model_id":"gpt-5.5","display_name":astral,
        "auth_type":"api_key","credential_id":"cred_1"});
    let normalized = normalize_registered_hosted_model(&raw, &snapshot, "now").unwrap();
    assert_eq!(
        normalized.display_name,
        format!("{}{}", "😀".repeat(30), "a".repeat(19))
    );

    let trailing = format!("{}{} tail", "😀".repeat(30), "a".repeat(18));
    let raw = json!({"provider_id":"openai","model_id":"gpt-5.5","display_name":trailing,
        "auth_type":"api_key","credential_id":"cred_1"});
    let normalized = normalize_registered_hosted_model(&raw, &snapshot, "now").unwrap();
    assert_eq!(
        normalized.display_name,
        format!("{}{}", "😀".repeat(30), "a".repeat(18))
    );
}

// test-category: pure-logic
#[test]
fn refreshed_routine_preset_needs_a_cataloged_newer_model_and_falls_back_to_static() {
    assert_search_planning_presets();
    let catalog = ModelCatalog::new().unwrap();
    let newer_sol = ["gpt-6.3-sol".to_owned()];
    let routine =
        |snapshot: &ModelCatalogSnapshot, provider: &str, refreshed: Option<&[String]>| {
            snapshot
                .refreshed_routine_preset(provider, refreshed)
                .unwrap()
                .model
        };
    // Not cataloged yet: no provider is upgraded to a model Butler lacks.
    let snapshot = baseline(&catalog);
    assert_eq!(
        routine(&snapshot, "openai", Some(&newer_sol)),
        "openai/gpt-6.2-sol"
    );
    let newer_sonnet = ["claude-sonnet-5-1".to_owned()];
    assert_eq!(
        routine(&snapshot, "anthropic", Some(&newer_sonnet)),
        "anthropic/claude-sonnet-5-5"
    );
    // Cataloged (here as an extra model): the refresh upgrades to it.
    let mut sol = snapshot
        .find_model_metadata(Some("openai/gpt-6.1-sol"))
        .unwrap();
    sol.model_id = "gpt-6.3-sol".into();
    sol.model_ref = "openai/gpt-6.3-sol".into();
    let mut extended = input(Vec::new());
    extended.extra_models = vec![sol];
    let snapshot = catalog
        .snapshot(extended, &LocaleCollation::new("en-US").unwrap())
        .unwrap();
    assert_eq!(
        routine(&snapshot, "openai", Some(&newer_sol)),
        "openai/gpt-6.3-sol"
    );
    assert_eq!(routine(&snapshot, "openai", None), "openai/gpt-6.2-sol");
    assert_eq!(
        catalog.routine_preset("google").unwrap().model,
        "google/gemini-3.8-flash"
    );
}

fn assert_search_planning_presets() {
    let snapshot = baseline(&ModelCatalog::new().unwrap());
    for provider in &snapshot.view().providers {
        let Some(presets) = &provider.presets else {
            continue;
        };
        let selected = snapshot
            .search_planning_preset(&provider.provider_id)
            .unwrap();
        let expected = presets.planning.as_ref().unwrap_or(&presets.routine);
        assert_eq!(&selected, expected);
        let model = snapshot
            .find_static_model_metadata(Some(&selected.model))
            .unwrap();
        assert_eq!(model.provider_id, provider.provider_id);
        assert!(model.runtime_supported);
        assert!(model.supports_preset_effort(selected.effort));
        let has_light_model = provider
            .models
            .iter()
            .any(|model| model.runtime_supported && model.tier == Some(ModelTier::Efficient));
        assert_eq!(
            presets.planning.is_some(),
            has_light_model,
            "{}",
            provider.provider_id
        );
        if presets.planning.is_some() {
            assert_eq!(model.tier, Some(ModelTier::Efficient));
        }
    }
    assert!(snapshot.search_planning_preset("local").is_none());
    assert!(snapshot.search_planning_preset("custom").is_none());
}
