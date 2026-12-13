use super::*;
use butler_turn::btcc::{ModelRoundTool, ToolCallOrigin, ToolChoice};
use serde_json::Map;

// test-category: format-pin
#[test]
fn serializers_preserve_gemini_levels_and_openai_stable_prefix_identity() {
    super::gemini_schema::schemas_and_plain_tool_results();
    super::sizing::sizing_counts_image_allowance_and_preserves_complete_wire_bytes();
    super::sizing::long_history_sizing_matches_full_projection();
    super::sizing::native_carrier_sizing_counts_tool_images_by_allowance();
    let (catalog, snapshot) = catalog();
    drop(catalog);
    let messages = [ModelRoundMessage {
        role: ModelRoundRole::User,
        content: "hello".into(),
        tool_call_id: None,
        name: None,
        tool_calls: None,
        image_attachments: Vec::new(),
        provider_data: None,
        request_segment_kind: None,
        operation_result_reference: None,
        operation_result_call_id: None,
        continuation_item_id: Some("turn-item-0".into()),
    }];
    let cancellation = CancellationToken::new();
    let mut request = request(
        "openai/gpt-5.5",
        &messages,
        &ReasoningEffort::Medium,
        cancellation,
        None,
    );
    request.instructions = Some("PREFIX dynamic");
    let stable = serde_json::json!({
        "schemaVersion":"butler.stable-provider-cache-prefix.v1",
        "stablePrefixRevision":"revision-1",
        "toolProfileRevision":"tools-1",
        "instructionPrefix":"PREFIX"
    });
    let route = serde_json::json!({
        "schemaVersion":"butler.model-route-request.v1",
        "routeDigest":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "cursor":0,
        "modelRef":"openai/gpt-5.5"
    });
    request.stable_provider_cache_prefix = Some(&stable);
    request.route_context = Some(&route);
    let mut config = ProviderRequestConfig {
        metadata: snapshot
            .find_model_metadata(Some("openai/gpt-5.5"))
            .unwrap(),
        wire_model: "gpt-5.5".into(),
        endpoint: Url::parse("https://api.openai.com/v1/responses").unwrap(),
        api_shape: None,
        auth: ProviderAuth::ApiKey(String::from("test-only").into()),
        policy: ProviderRoundPolicy {
            total: Duration::from_secs(1),
            idle: None,
            retry_base_ms: 0.0,
        },
        retry_attempts: 3.0,
        prompt_cache: ProviderPromptCachePolicy::default(),
        prompt_reasoning_effort: None,
    };
    let body = serialize::body(&request, &config, serialize::Carrier::Responses).unwrap();
    let encoded = butler_core::json::stringify(&body).unwrap();
    compiled_body_matches(&config);
    assert_eq!(
        encoded,
        r#"{"model":"gpt-5.5","tool_choice":"auto","reasoning":{"effort":"medium","summary":"auto"},"instructions":"PREFIX dynamic","max_output_tokens":64,"store":true,"input":"hello","stream":true}"#
    );
    let previous_auth = std::mem::replace(
        &mut config.auth,
        ProviderAuth::ChatGptPlan {
            authorization: "Bearer offline".to_owned().into(),
            registration: "fixture-registration".into(),
        },
    );
    let codex = serialize::body(&request, &config, serialize::Carrier::Responses).unwrap();
    config.auth = previous_auth;
    assert_eq!(
        butler_core::json::stringify(&codex).unwrap(),
        r#"{"model":"gpt-5.5","tool_choice":"auto","reasoning":{"effort":"medium","summary":"auto"},"instructions":"PREFIX dynamic","store":false,"input":[{"role":"user","content":[{"type":"input_text","text":"hello"}]}],"stream":true,"text":{"verbosity":"medium"}}"#,
        "Codex keeps its control fields and field order"
    );
    let identity = serialize::provider_cache_identity(&body, &encoded, &request, &config)
        .unwrap()
        .unwrap();
    assert_eq!(identity["providerId"], "openai");
    assert_eq!(identity["serializedStablePrefixBytes"], 111);
    assert_eq!(
        identity["capabilityDigest"],
        "4f53cda18c2baa0c0354bb5f9a3ecbe5ed12ab4d8e11ba873c2f11161202b945"
    );
    assert_eq!(
        identity["serializedStablePrefixSha256"],
        "2ff58e195251b3132738dd1c56552d4027d222c66cef16c69dcab8cea40f1e2e"
    );

    let prior = serde_json::json!({"provider":"openai","toolSurfaceDigest":"a".repeat(64),
        "providerRouteIdentity":identity,"sent":{"toolMessages":0,"userMessages":0},"statelessInput":[]});
    let mut changed_route = route.clone();
    changed_route["toolSurfaceDigest"] = serde_json::json!("b".repeat(64));
    request.continuation = Some(&prior);
    request.route_context = Some(&changed_route);
    let replacement = [ModelRoundTool {
        name: "tool_search".into(),
        description: "discover".into(),
        parameters: Map::new(),
        concurrency_safe: None,
        transcript_visibility: None,
        handler_validates_arguments: None,
        tool_contract_version: None,
    }];
    request.tools = &replacement;
    let changed = serialize::body(&request, &config, serialize::Carrier::Responses).unwrap();
    let changed_encoded = butler_core::json::stringify(&changed).unwrap();
    let new_identity =
        serialize::provider_cache_identity(&changed, &changed_encoded, &request, &config)
            .unwrap()
            .unwrap();
    assert_ne!(
        new_identity["capabilityDigest"], identity["capabilityDigest"],
        "legitimate phase changes create a new cache prefix without ending the Turn"
    );
    request.tools = &[];
    request.continuation = None;
    request.route_context = Some(&route);
    config.metadata.provider_id = "local".into();
    assert!(
        serialize::provider_cache_identity(&body, &encoded, &request, &config)
            .unwrap()
            .is_none(),
        "OpenAI cache identity must not reject local or other carriers"
    );
    config.metadata.provider_id = "openai".into();
    let mut gemini_request = request;
    gemini_request.reasoning_effort = &ReasoningEffort::Xhigh;
    let gemini = serialize::body(&gemini_request, &config, serialize::Carrier::Gemini).unwrap();
    assert_eq!(
        gemini.pointer("/generationConfig/thinkingConfig/thinkingLevel"),
        Some(&serde_json::json!("HIGH"))
    );
}

// test-category: pure-logic
#[test]
fn local_text_protocol_repairs_tool_markers_and_hides_reasoning_but_not_user_fences() {
    {
        let messages = [ModelRoundMessage {
            role: ModelRoundRole::User,
            content: "find it".into(),
            tool_call_id: None,
            name: None,
            tool_calls: None,
            image_attachments: Vec::new(),
            provider_data: None,
            request_segment_kind: None,
            operation_result_reference: None,
            operation_result_call_id: None,
            continuation_item_id: Some("turn-item-0".into()),
        }];
        let tools = [ModelRoundTool {
            name: "search_web".into(),
            description: "Search".into(),
            parameters: Map::new(),
            concurrency_safe: None,
            transcript_visibility: None,
            handler_validates_arguments: None,
            tool_contract_version: None,
        }];
        let mut request = request(
            "local/test",
            &messages,
            &ReasoningEffort::None,
            CancellationToken::new(),
            None,
        );
        request.tools = &tools;
        let response = serde_json::json!({
            "choices":[{"message":{"role":"assistant","content":"<|tool_call>call: search_web {query:\"rust\",}<tool_call|>"}}]
        });
        let result = result::decode(
            response,
            "local",
            "local/test",
            serialize::Carrier::Chat { stream: false },
            0,
            &request,
            None,
        );
        assert_eq!(result.text, None);
        assert_eq!(result.tool_calls.len(), 1);
        assert_eq!(result.tool_calls[0].name, "search_web");
        assert_eq!(result.tool_calls[0].origin, Some(ToolCallOrigin::Text));
        assert_eq!(result.tool_calls[0].arguments["query"], "rust");
        let many = serde_json::json!({"choices":[{"message":{"content":
            r#"<tool_call>call: search_web {query:"rust"}</tool_call>"#.repeat(12)}}]});
        let many = result::decode(
            many,
            "local",
            "local/test",
            serialize::Carrier::Chat { stream: false },
            0,
            &request,
            None,
        );
        assert_eq!(
            many.tool_calls.len(),
            12,
            "never silently omit the ninth call"
        );
    }
    {
        let messages = [ModelRoundMessage {
            role: ModelRoundRole::User,
            content: "explain".into(),
            tool_call_id: None,
            name: None,
            tool_calls: None,
            image_attachments: Vec::new(),
            provider_data: None,
            request_segment_kind: None,
            operation_result_reference: None,
            operation_result_call_id: None,
            continuation_item_id: Some("turn-item-0".into()),
        }];
        let tools = [ModelRoundTool {
            name: "search_web".into(),
            description: "Search".into(),
            parameters: Map::new(),
            concurrency_safe: None,
            transcript_visibility: None,
            handler_validates_arguments: None,
            tool_contract_version: None,
        }];
        let mut input = request(
            "local/test",
            &messages,
            &ReasoningEffort::None,
            CancellationToken::new(),
            None,
        );
        input.tools = &tools;
        let response = serde_json::json!({
            "choices":[{"message":{"role":"assistant","content":[
                {"text":"analysis:\nprivate reasoning\n<|channel|final|>Visible  \n\n\n```text\nanalysis: preserved\n```"},
                {"text":"\n<|tool_call>call: unknown_tool {}<tool_call|>"}
            ]}}]
        });

        let result = result::decode(
            response,
            "local",
            "local/test",
            serialize::Carrier::Chat { stream: false },
            0,
            &input,
            None,
        );

        assert_eq!(
            result.text.as_deref(),
            Some("Visible\n\n```text\nanalysis: preserved\n```")
        );
        assert_eq!(
            result.tool_calls,
            [] as [butler_turn::btcc::ModelRoundToolCall; 0]
        );
    }
}

pub(super) fn carrier_config(
    metadata: ModelProviderMetadata,
    wire_model: &str,
) -> ProviderRequestConfig {
    ProviderRequestConfig {
        metadata,
        wire_model: wire_model.into(),
        endpoint: Url::parse("https://provider.invalid/v1").unwrap(),
        api_shape: None,
        auth: ProviderAuth::ApiKey(String::from("test-only").into()),
        policy: ProviderRoundPolicy {
            total: Duration::from_secs(1),
            idle: None,
            retry_base_ms: 0.0,
        },
        retry_attempts: 3.0,
        prompt_cache: ProviderPromptCachePolicy::default(),
        prompt_reasoning_effort: None,
    }
}

#[test]
fn non_openai_carriers_preserve_source_defaults_and_stateless_items() {
    let (_, snapshot) = catalog();
    let tools = [ModelRoundTool {
        name: "search_web".into(),
        description: "Search".into(),
        parameters: Map::new(),
        concurrency_safe: None,
        transcript_visibility: None,
        handler_validates_arguments: None,
        tool_contract_version: None,
    }];
    let messages = [
        ModelRoundMessage {
            role: ModelRoundRole::User,
            content: "hello".into(),
            tool_call_id: None,
            name: None,
            tool_calls: None,
            image_attachments: Vec::new(),
            provider_data: None,
            request_segment_kind: None,
            operation_result_reference: None,
            operation_result_call_id: None,
            continuation_item_id: Some("turn-item-0".into()),
        },
        ModelRoundMessage {
            role: ModelRoundRole::Assistant,
            content: "ignored fallback".into(),
            tool_call_id: None,
            name: None,
            tool_calls: None,
            image_attachments: Vec::new(),
            provider_data: Some(serde_json::json!([{
                "type":"reasoning",
                "id":"reasoning-1",
                "summary":[]
            }])),
            request_segment_kind: None,
            operation_result_reference: None,
            operation_result_call_id: None,
            continuation_item_id: Some("turn-item-1".into()),
        },
    ];
    let cancellation = CancellationToken::new();
    let mut input = request(
        "fixture/model",
        &messages,
        &ReasoningEffort::Medium,
        cancellation,
        None,
    );
    input.max_output_tokens = None;
    input.tools = &tools;
    input.tool_choice = Some(ToolChoice::Required);

    let anthropic = carrier_config(
        snapshot
            .find_model_metadata(Some("anthropic/claude-fable-5"))
            .unwrap(),
        "claude-fable-5",
    );
    let anthropic_body =
        serialize::body(&input, &anthropic, serialize::Carrier::Anthropic).unwrap();
    assert_eq!(anthropic_body["max_tokens"].as_u64(), Some(128_000));
    assert_eq!(anthropic_body["thinking"]["type"], "adaptive");
    assert_eq!(anthropic_body["thinking"]["display"], "summarized");
    assert_eq!(anthropic_body["tool_choice"]["type"], "any");

    for (model, effort, expected) in [
        ("claude-opus-4-7", ReasoningEffort::Xhigh, "xhigh"),
        ("claude-sonnet-4-6", ReasoningEffort::Max, "max"),
    ] {
        let metadata = snapshot
            .find_model_metadata(Some(&format!("anthropic/{model}")))
            .unwrap();
        let config = carrier_config(metadata, model);
        let input = request(model, &messages, &effort, CancellationToken::new(), None);
        let body = serialize::body(&input, &config, serialize::Carrier::Anthropic).unwrap();
        assert_eq!(body["thinking"]["type"], "adaptive", "{model}");
        assert_eq!(body["output_config"]["effort"], expected, "{model}");
        assert!(body["thinking"].get("budget_tokens").is_none());
        assert!(body.get("budget_tokens").is_none());
        assert!(body.get("temperature").is_none());
    }

    let max_effort = ReasoningEffort::Max;
    let mut haiku_input = request(
        "anthropic/claude-haiku-4-5",
        &messages,
        &max_effort,
        CancellationToken::new(),
        None,
    );
    haiku_input.max_output_tokens = None;
    let haiku = carrier_config(
        snapshot
            .find_model_metadata(Some("anthropic/claude-haiku-4-5"))
            .unwrap(),
        "claude-haiku-4-5",
    );
    let haiku_body = serialize::body(&haiku_input, &haiku, serialize::Carrier::Anthropic).unwrap();
    assert_eq!(haiku_body["thinking"]["budget_tokens"], 32768);
    assert_eq!(haiku_body["thinking"]["display"], "summarized");
    haiku_input.reasoning_effort = &ReasoningEffort::None;
    let disabled = serialize::body(&haiku_input, &haiku, serialize::Carrier::Anthropic).unwrap();
    assert_eq!(disabled["thinking"], serde_json::json!({"type":"disabled"}));

    let hosted_responses = carrier_config(
        snapshot
            .find_model_metadata(Some("opencode-go/gpt-5.6-luna"))
            .unwrap(),
        "gpt-5.6-luna",
    );
    let hosted_body =
        serialize::body(&input, &hosted_responses, serialize::Carrier::Responses).unwrap();
    assert!(hosted_body.get("store").is_none());
    assert!(hosted_body["reasoning"].get("summary").is_none());
    assert_eq!(hosted_body["tools"][0]["strict"], false);
    assert_eq!(hosted_body["input"][1]["id"], "reasoning-1");

    let mut local_metadata = snapshot
        .find_model_metadata(Some("qwen/qwen3.7-max"))
        .unwrap();
    local_metadata.provider_id = "local".into();
    local_metadata.model_ref = "local/test".into();
    local_metadata.model_id = "test".into();
    let local = carrier_config(local_metadata, "test");
    let local_body =
        serialize::body(&input, &local, serialize::Carrier::Chat { stream: false }).unwrap();
    assert!(
        local_body["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("use only the structured tool-call channel")
    );

    let mut listed = local.metadata.clone();
    use crate::models::ReasoningEffort as Effort;
    listed.reasoning_efforts = vec![Effort::Default, Effort::Low, Effort::Medium, Effort::High];
    let listed = carrier_config(listed, "test");
    let wire = |effort: &ReasoningEffort| {
        let input = request("test", &messages, effort, CancellationToken::new(), None);
        let chat = serialize::Carrier::Chat { stream: false };
        serialize::body(&input, &listed, chat).unwrap()["reasoning_effort"].clone()
    };
    assert!(wire(&ReasoningEffort::Default).is_null());
    assert_eq!(wire(&ReasoningEffort::Low), "low");

    let mut llama_metadata = local.metadata.clone();
    llama_metadata.model_id = "budget-model".into();
    llama_metadata.reasoning_efforts = vec![
        crate::models::ReasoningEffort::None,
        crate::models::ReasoningEffort::High,
    ];
    llama_metadata.local_reasoning_budget_ratio = Some(0.25);
    llama_metadata.max_output_tokens = Some(1001.0);
    llama_metadata.platform = Some(crate::models::LocalModelPlatform::LlamaCpp);
    let llama = carrier_config(llama_metadata, "budget-model");
    let llama_body =
        serialize::body(&input, &llama, serialize::Carrier::Chat { stream: false }).unwrap();
    assert_eq!(llama_body["thinking_budget_tokens"], 250.0);
    assert!(llama_body.get("reasoning_effort").is_none());
}

fn compiled_body_matches(config: &ProviderRequestConfig) {
    let history = super::super::prefix_diagnostics::History::default();
    let mut sizing = super::super::prefix_diagnostics::components::Cache::default();
    for body in [
        serde_json::json!({"model":"gpt-6-luna","input":[]}),
        serde_json::json!({"model":"gpt-6-luna","input":"single\n한글"}),
        serde_json::json!({"input":[{"output":"escaped\nline\r\t\""},{"n":1e20}]}),
        serde_json::json!({"messages":[{"role":"user","content":"안녕 👋"}]}),
        serde_json::json!({"contents":[{"parts":[{"text":"latest state"}]}],"2":2,"0":0}),
        serde_json::json!({"input":null,"messages":["unused"]}),
        serde_json::json!({"model":"no input"}),
        serde_json::from_str(r#"{"input":[{"role":"user","content":"old"}]}"#).unwrap(),
        serde_json::from_str(r#"{"input":[{"role":"user","content":"old"},"appended"]}"#).unwrap(),
        serde_json::from_str(r#"{"input":[{"role":"user","content":"latest"}]}"#).unwrap(),
        serde_json::from_str(r#"{"input":[{"content":"latest","role":"user"}]}"#).unwrap(),
        serde_json::from_str(r#"{"input":[{"role":"user","content":"old"}]}"#).unwrap(),
    ] {
        for _ in 0..2 {
            if let Some(items) = body.get("input").and_then(serde_json::Value::as_array) {
                assert_eq!(
                    sizing.array_sizing(items).unwrap().0,
                    butler_core::json::stringify(&serde_json::Value::Array(items.clone())).unwrap()
                );
            }
            let compiled = history.prepare(&body, config).unwrap();
            compiled.assert_matches(
                &super::super::prefix_diagnostics::History::default()
                    .prepare(&body, config)
                    .unwrap(),
            );
            assert_eq!(
                compiled.body_json(&body).unwrap(),
                butler_core::json::stringify(&body).unwrap()
            );
        }
    }
}
