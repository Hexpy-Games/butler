use std::time::Duration;

use serde_json::{Map, json};
use tokio_util::sync::CancellationToken;
use url::Url;

use super::*;
use crate::models::{
    ModelCatalog, ModelCatalogSnapshotInput, PromptCacheBoundary, PromptJsonSchema,
    PromptUsageAttribution, ProviderAuth, ProviderPromptCachePolicy, ProviderRoundPolicy,
};
use butler_core::locale::LocaleCollation;

fn config(model_ref: &str) -> ProviderRequestConfig {
    let catalog = ModelCatalog::new().unwrap();
    let snapshot = catalog
        .snapshot(
            ModelCatalogSnapshotInput {
                configured_local: vec![],
                extra_models: vec![],
                registered_models: vec![],
                credential_views: vec![],
                default_model_ref: None,
                generated_at: "now".into(),
            },
            &LocaleCollation::new("en-US").unwrap(),
        )
        .unwrap();
    let metadata = snapshot.find_model_metadata(Some(model_ref)).unwrap();
    ProviderRequestConfig {
        wire_model: metadata.model_id.clone(),
        api_shape: metadata.hosted_api_shape,
        metadata,
        endpoint: Url::parse("http://fixture.test/v1").unwrap(),
        auth: ProviderAuth::ApiKey(String::from("fixture").into()),
        policy: ProviderRoundPolicy {
            total: Duration::from_secs(1),
            idle: None,
            retry_base_ms: 0.0,
        },
        retry_attempts: 1.0,
        prompt_cache: ProviderPromptCachePolicy::default(),
        prompt_reasoning_effort: None,
    }
}

fn usage() -> PromptUsageAttribution<'static> {
    PromptUsageAttribution {
        root_session_id: None,
        role: None,
        turn_id: None,
        phase: None,
        round_index: None,
        reasoning_effort: None,
        requested_output_tokens: Some(321.0),
        budget_state: None,
        budget_state_source: None,
        prompt_sections: None,
    }
}

fn request<'a>(
    reasoning: &'a ReasoningEffort,
    usage: &'a PromptUsageAttribution<'a>,
) -> ProviderPromptRequest<'a> {
    ProviderPromptRequest {
        prompt: "Hello",
        model: None,
        reasoning_effort: Some(reasoning),
        instructions: Some("  System  "),
        response_format: None,
        cache_scope: None,
        cache_boundary: None,
        cancellation: CancellationToken::new(),
        attachments: &[],
        butler_data: None,
        usage_attribution: Some(usage),
        stream_observer: None,
        provider_retry_attempts: None,
    }
}

fn wire(
    request: &ProviderPromptRequest<'_>,
    config: &ProviderRequestConfig,
    carrier: Carrier,
) -> String {
    butler_core::json::stringify(&body(request, config, carrier).unwrap().body).unwrap()
}

#[test]
fn hosted_prompt_wire_bodies_follow_each_carrier_contract() {
    // non openai prompt bodies match each carrier contract
    {
        let usage = usage();
        let anthropic = request(&ReasoningEffort::High, &usage);
        let mut anthropic_config = config("anthropic/claude-haiku-4-5");
        anthropic_config.endpoint = Url::parse("https://api.anthropic.com/v1/messages").unwrap();
        assert!(!wire(&anthropic, &anthropic_config, Carrier::Anthropic).contains("cache_control"));
        assert_eq!(
            wire(&anthropic, &anthropic_config, Carrier::Anthropic,),
            r#"{"model":"claude-haiku-4-5","max_tokens":321,"system":"System","thinking":{"type":"enabled","budget_tokens":8192},"messages":[{"role":"user","content":"Hello"}]}"#
        );

        let gemini = request(&ReasoningEffort::Low, &usage);
        assert_eq!(
            wire(&gemini, &config("google/gemini-3.8-flash"), Carrier::Gemini,),
            r#"{"systemInstruction":{"parts":[{"text":"System"}]},"generationConfig":{"thinkingConfig":{"thinkingLevel":"LOW"},"maxOutputTokens":321},"contents":[{"role":"user","parts":[{"text":"Hello"}]}]}"#
        );

        let qwen = request(&ReasoningEffort::None, &usage);
        assert_eq!(
            wire(
                &qwen,
                &config("qwen/qwen3.7-max"),
                Carrier::Chat { stream: true },
            ),
            r#"{"model":"qwen3.7-max","max_tokens":321,"messages":[{"role":"system","content":"System"},{"role":"user","content":"Hello"}],"stream":true,"enable_thinking":false}"#
        );
    }
    // hosted responses schema matches the responses contract
    {
        let usage = usage();
        let schema = Map::from_iter([("type".into(), json!("object"))]);
        let mut request = request(&ReasoningEffort::High, &usage);
        request.response_format = Some(PromptJsonSchema {
            name: "answer",
            schema: &schema,
            strict: Some(false),
        });
        assert_eq!(
            wire(&request, &config("xai/grok-4.5"), Carrier::Responses,),
            r#"{"model":"grok-4.5","instructions":"System","input":"Hello","reasoning":{"effort":"high"},"text":{"format":{"type":"json_schema","name":"answer","schema":{"type":"object"},"strict":false}}}"#
        );
    }
    // anthropic and gemini carry the schema in the system text
    {
        let usage = usage();
        let schema = Map::from_iter([("type".into(), json!("object"))]);
        let mut request = request(&ReasoningEffort::High, &usage);
        request.response_format = Some(PromptJsonSchema {
            name: "answer",
            schema: &schema,
            strict: Some(true),
        });
        assert_eq!(
            wire(
                &request,
                &config("anthropic/claude-sonnet-5-5"),
                Carrier::Anthropic,
            ),
            r#"{"model":"claude-sonnet-5-5","max_tokens":321,"system":"System\n\nReturn exactly one JSON object matching the following JSON Schema. Do not wrap it in Markdown or add explanatory text.\n{\"type\":\"object\"}","thinking":{"type":"adaptive"},"output_config":{"effort":"high"},"messages":[{"role":"user","content":"Hello"}]}"#
        );
        assert_eq!(
            wire(
                &request,
                &config("google/gemini-3.8-flash"),
                Carrier::Gemini
            ),
            r#"{"systemInstruction":{"parts":[{"text":"System\n\nReturn exactly one JSON object matching the following JSON Schema. Do not wrap it in Markdown or add explanatory text.\n{\"type\":\"object\"}"}]},"generationConfig":{"thinkingConfig":{"thinkingLevel":"HIGH"},"maxOutputTokens":321},"contents":[{"role":"user","parts":[{"text":"Hello"}]}]}"#
        );
    }
    // openai cache boundary matches the responses contract
    {
        let usage = usage();
        let schema = Map::from_iter([("type".into(), json!("object"))]);
        let mut request = request(&ReasoningEffort::High, &usage);
        request.prompt = "StableDynamic";
        request.instructions = Some("System");
        request.cache_scope = Some("scope");
        request.cache_boundary = Some(PromptCacheBoundary {
            stable_prefix: "Stable",
            dynamic_suffix: "Dynamic",
        });
        request.response_format = Some(PromptJsonSchema {
            name: "answer",
            schema: &schema,
            strict: Some(false),
        });
        let mut config = config("openai/gpt-5.6-sol");
        config.prompt_cache.key_prefix = Some("fixture".into());
        assert_eq!(
            wire(&request, &config, Carrier::Responses),
            r#"{"max_output_tokens":321,"model":"gpt-5.6-sol","store":true,"prompt_cache_key":"fixture:scope","prompt_cache_options":{"mode":"explicit"},"instructions":"System","text":{"format":{"type":"json_schema","name":"answer","schema":{"type":"object"},"strict":false}},"reasoning":{"effort":"high"},"input":[{"role":"user","content":[{"type":"input_text","text":"Stable","prompt_cache_breakpoint":{"mode":"explicit"}},{"type":"input_text","text":"Dynamic"}]}]}"#
        );
    }
    // unsupported openai cache boundary keeps flat input and retention
    {
        let usage = usage();
        let mut request = request(&ReasoningEffort::High, &usage);
        request.prompt = "StableDynamic";
        request.instructions = Some("System");
        request.cache_scope = Some("scope");
        request.cache_boundary = Some(PromptCacheBoundary {
            stable_prefix: "Stable",
            dynamic_suffix: "Dynamic",
        });
        let mut config = config("openai/gpt-5.5");
        config.prompt_cache.key_prefix = Some("fixture".into());
        config.prompt_cache.retention = Some(PromptCacheRetention::Hours24);
        let wire = body(&request, &config, Carrier::Responses).unwrap();
        assert_eq!(
            butler_core::json::stringify(&wire.body).unwrap(),
            r#"{"max_output_tokens":321,"model":"gpt-5.5","store":true,"prompt_cache_key":"fixture:scope","prompt_cache_retention":"24h","instructions":"System","reasoning":{"effort":"high"},"input":"StableDynamic"}"#
        );
        assert_eq!(wire.cache_retention, Some(PromptCacheRetention::Hours24));
    }
    // openai prompt uses configured reasoning only when request omits it
    {
        let usage = usage();
        let explicit = ReasoningEffort::High;
        let mut request = request(&explicit, &usage);
        request.reasoning_effort = None;
        request.instructions = None;
        request.response_format = None;
        let mut config = config("openai/gpt-5.5");
        config.prompt_reasoning_effort = Some(ReasoningEffort::Low);
        assert_eq!(
            wire(&request, &config, Carrier::Responses),
            r#"{"max_output_tokens":321,"model":"gpt-5.5","store":true,"reasoning":{"effort":"low"},"input":"Hello"}"#
        );
        request.reasoning_effort = Some(&explicit);
        assert!(wire(&request, &config, Carrier::Responses).contains(r#""effort":"high""#));
    }
}

#[test]
fn newly_registered_hosted_models_use_their_source_wire_reasoning() {
    let usage = usage();
    let request = request(&ReasoningEffort::High, &usage);
    let anthropic = body(
        &request,
        &config("anthropic/claude-fable-5-1"),
        Carrier::Anthropic,
    )
    .unwrap()
    .body;
    assert_eq!(anthropic["thinking"], json!({"type":"adaptive"}));
    assert_eq!(anthropic["output_config"], json!({"effort":"high"}));

    for (model, effort, expected) in [
        ("anthropic/claude-opus-4-7", ReasoningEffort::Xhigh, "xhigh"),
        ("anthropic/claude-sonnet-4-6", ReasoningEffort::Max, "max"),
    ] {
        let request = self::request(&effort, &usage);
        let body = body(&request, &config(model), Carrier::Anthropic)
            .unwrap()
            .body;
        assert_eq!(body["thinking"]["type"], "adaptive", "{model}");
        assert_eq!(body["output_config"]["effort"], expected, "{model}");
        assert!(body["thinking"].get("budget_tokens").is_none());
        assert!(body.get("budget_tokens").is_none());
        assert!(body.get("temperature").is_none());
    }
    let none = self::request(&ReasoningEffort::None, &usage);
    let off = body(
        &none,
        &config("anthropic/claude-opus-4-7"),
        Carrier::Anthropic,
    )
    .unwrap()
    .body;
    assert_eq!(off["thinking"], json!({"type":"disabled"}));
    assert!(off.get("output_config").is_none());

    let go = body(
        &request,
        &config("opencode-go/glm-5.3"),
        Carrier::Chat { stream: true },
    )
    .unwrap()
    .body;
    assert_eq!(go["reasoning_effort"], "high");
    let older_go = body(
        &request,
        &config("opencode-go/glm-5.2"),
        Carrier::Chat { stream: true },
    )
    .unwrap()
    .body;
    assert_eq!(older_go["reasoning_effort"], "high");
    let no_levels = body(
        &request,
        &config("opencode-go/mimo-v2.6-flash"),
        Carrier::Chat { stream: true },
    )
    .unwrap()
    .body;
    assert!(no_levels.get("reasoning_effort").is_none());
    let default = self::request(&ReasoningEffort::Default, &usage);
    let hosted_config = config("openai/gpt-5.5");
    let hosted = body(&default, &hosted_config, Carrier::Responses).unwrap();
    assert_eq!(
        hosted.body["reasoning"]["effort"],
        hosted_config.metadata.default_reasoning_effort.as_str()
    );

    let mut local = config("opencode-go/glm-5.3");
    local.metadata.provider_id = "local".into();
    local.metadata.local_reasoning_budget_ratio = None;
    local.metadata.reasoning_efforts = vec![
        ReasoningEffort::Default,
        ReasoningEffort::Low,
        ReasoningEffort::Medium,
        ReasoningEffort::High,
    ];
    for (effort, expected) in [
        (ReasoningEffort::Default, None),
        (ReasoningEffort::Low, Some("low")),
        (ReasoningEffort::Xhigh, None),
    ] {
        let request = self::request(&effort, &usage);
        let body = body(&request, &local, Carrier::Chat { stream: false })
            .unwrap()
            .body;
        assert_eq!(
            body.get("reasoning_effort").and_then(Value::as_str),
            expected
        );
    }
}
