use serde_json::{Map, Value, json};

use crate::models::{
    ChatStructuredOutput, KIMI_ADAPTIVE_MODELS, ProviderPromptRequest, ProviderRequestConfig,
    ReasoningEffort,
};
use butler_turn::btcc::ModelRoundError;

pub(super) fn anthropic(
    request: &ProviderPromptRequest<'_>,
    config: &ProviderRequestConfig,
    prompt: &str,
    reasoning: Option<ReasoningEffort>,
) -> Result<Value, ModelRoundError> {
    let mut body = Map::new();
    body.insert("model".into(), config.wire_model.clone().into());
    body.insert(
        "max_tokens".into(),
        // Messages requires a limit; without a requested one, the catalog's.
        [
            request
                .usage_attribution
                .and_then(|value| value.requested_output_tokens),
            config.metadata.max_output_tokens,
        ]
        .into_iter()
        .flatten()
        .filter_map(|value| value.to_string().parse::<u64>().ok())
        .find(|value| *value > 0)
        .unwrap_or(4096)
        .into(),
    );
    if let Some(instructions) = schema_instructions(request)? {
        body.insert("system".into(), instructions.into());
    }
    let claude5 = crate::models::ANTHROPIC_ADAPTIVE_MODELS.iter().any(|base| {
        config.wire_model == *base
            || config
                .wire_model
                .strip_prefix(base)
                .and_then(|suffix| suffix.strip_prefix('-'))
                .is_some_and(|version| {
                    !version.is_empty() && version.bytes().all(|byte| byte.is_ascii_digit())
                })
    });
    if offered(config, reasoning) == Some("none") {
        // A row offers `none` only where the model accepts the API's off switch.
        body.insert("thinking".into(), json!({"type":"disabled"}));
    } else if claude5 {
        body.insert("thinking".into(), json!({"type":"adaptive"}));
        if let Some(reasoning) = reasoning.filter(|value| *value != ReasoningEffort::None) {
            body.insert(
                "output_config".into(),
                json!({"effort":super::effort(reasoning)}),
            );
        }
    } else if config.wire_model == crate::models::ANTHROPIC_BUDGET_MODEL {
        body.insert(
            "thinking".into(),
            reasoning
                .filter(|value| *value != ReasoningEffort::None)
                .map_or_else(
                    || json!({"type":"disabled"}),
                    |value| json!({"type":"enabled","budget_tokens":super::anthropic_budget(value)}),
                ),
        );
    } else if let Some(effort) = offered(config, reasoning) {
        // Other Messages-API models: the API's own effort field.
        body.insert("output_config".into(), json!({"effort":effort}));
    }
    body.insert("messages".into(), json!([{"role":"user","content":prompt}]));
    Ok(Value::Object(body))
}

pub(super) fn gemini(
    request: &ProviderPromptRequest<'_>,
    _config: &ProviderRequestConfig,
    prompt: &str,
    reasoning: Option<ReasoningEffort>,
) -> Result<Value, ModelRoundError> {
    let mut body = Map::new();
    if let Some(instructions) = schema_instructions(request)? {
        body.insert(
            "systemInstruction".into(),
            json!({"parts":[{"text":instructions}]}),
        );
    }
    let mut generation = Map::new();
    if let Some(reasoning) = reasoning {
        generation.insert(
            "thinkingConfig".into(),
            json!({"thinkingLevel":super::gemini_level(reasoning)}),
        );
    }
    if let Some(output) = request
        .usage_attribution
        .and_then(|value| value.requested_output_tokens)
        .filter(|value| *value != 0.0 && !value.is_nan())
    {
        generation.insert("maxOutputTokens".into(), output.into());
    }
    if !generation.is_empty() {
        body.insert("generationConfig".into(), Value::Object(generation));
    }
    body.insert(
        "contents".into(),
        json!([{"role":"user","parts":[{"text":prompt}]}]),
    );
    Ok(Value::Object(body))
}

pub(super) fn chat(
    request: &ProviderPromptRequest<'_>,
    config: &ProviderRequestConfig,
    prompt: &str,
    reasoning: Option<ReasoningEffort>,
) -> Result<Value, ModelRoundError> {
    let provider = config.metadata.provider_id.as_str();
    let mut instructions = request.instructions.map(str::to_owned);
    let mut response_format = request.response_format.as_ref().map(schema_value);
    if config.metadata.chat_wire_policy.structured_output == ChatStructuredOutput::JsonObject
        && request.response_format.is_some()
    {
        instructions = schema_instructions(request)?;
        response_format = Some(json!({"type":"json_object"}));
    }
    let mut messages = Vec::new();
    if let Some(instructions) = instructions
        .as_deref()
        .map(butler_core::public_text::trim_js_whitespace)
        .filter(|value| !value.is_empty())
    {
        messages.push(json!({"role":"system","content":instructions}));
    }
    messages.push(json!({"role":"user","content":prompt}));
    let mut body = Map::new();
    if !matches!(provider, "kimi" | "qwen") {
        body.insert("temperature".into(), 0.into());
    }
    body.insert("model".into(), config.wire_model.clone().into());
    let attributed_output = request
        .usage_attribution
        .and_then(|value| value.requested_output_tokens)
        .filter(|value| *value != 0.0 && !value.is_nan());
    let output = attributed_output.or_else(|| {
        (provider == "local")
            .then_some(config.metadata.max_output_tokens)
            .flatten()
            .filter(|value| value.is_finite() && *value > 0.0)
            .map(f64::trunc)
    });
    if let Some(output) = output {
        body.insert(
            if provider == "kimi" {
                "max_completion_tokens"
            } else {
                "max_tokens"
            }
            .into(),
            output.into(),
        );
    }
    body.insert("messages".into(), Value::Array(messages));
    body.insert("stream".into(), (provider != "local").into());
    chat_reasoning(&mut body, config, reasoning)?;
    config
        .metadata
        .chat_wire_policy
        .apply(&mut body, offered(config, reasoning));
    if let Some(format) = response_format {
        body.insert("response_format".into(), format);
    }
    Ok(Value::Object(body))
}

/// The requested effort when the model offers it, `none` included.
fn offered(
    config: &ProviderRequestConfig,
    reasoning: Option<ReasoningEffort>,
) -> Option<&'static str> {
    reasoning
        .map(ReasoningEffort::as_str)
        .filter(|name| config.metadata.offers_effort(name))
}

fn chat_reasoning(
    body: &mut Map<String, Value>,
    config: &ProviderRequestConfig,
    reasoning: Option<ReasoningEffort>,
) -> Result<(), ModelRoundError> {
    let provider = config.metadata.provider_id.as_str();
    match (provider, reasoning) {
        ("zai" | "zai-api" | "xai", Some(reasoning)) if reasoning != ReasoningEffort::None => {
            body.insert("reasoning_effort".into(), super::effort(reasoning).into());
        }
        ("qwen", Some(reasoning)) => {
            body.insert(
                "enable_thinking".into(),
                (reasoning != ReasoningEffort::None).into(),
            );
        }
        ("kimi", Some(reasoning))
            if KIMI_ADAPTIVE_MODELS.contains(&config.wire_model.as_str())
                && reasoning != ReasoningEffort::None =>
        {
            body.insert("reasoning_effort".into(), super::effort(reasoning).into());
        }
        ("kimi", Some(reasoning)) => {
            body.insert(
                "thinking".into(),
                json!({"type":if reasoning == ReasoningEffort::None {"disabled"} else {"enabled"}}),
            );
        }
        ("local", value) => local_reasoning(body, config, value)?,
        _ => {}
    }
    Ok(())
}

fn local_reasoning(
    body: &mut Map<String, Value>,
    config: &ProviderRequestConfig,
    reasoning: Option<ReasoningEffort>,
) -> Result<(), ModelRoundError> {
    let native = config.metadata.local_reasoning_budget_ratio.is_none()
        && config
            .metadata
            .reasoning_efforts
            .iter()
            .any(|value| *value != ReasoningEffort::None);
    if native {
        let Some(reasoning) = reasoning else {
            return Ok(());
        };
        if reasoning == ReasoningEffort::Default
            || !config.metadata.reasoning_efforts.contains(&reasoning)
        {
            return Ok(());
        }
        body.insert("reasoning_effort".into(), super::effort(reasoning).into());
    } else if config.metadata.platform == Some(crate::models::LocalModelPlatform::LlamaCpp)
        && let (Some(ratio), Some(max)) = (
            config.metadata.local_reasoning_budget_ratio,
            config.metadata.max_output_tokens,
        )
        && ratio.is_finite()
        && ratio > 0.0
        && max.is_finite()
        && max.trunc() > 0.0
    {
        let budget = (max.trunc() * ratio.min(1.0)).round();
        if budget > 0.0 {
            body.insert("thinking_budget_tokens".into(), budget.into());
        }
    }
    Ok(())
}

fn schema_instructions(
    request: &ProviderPromptRequest<'_>,
) -> Result<Option<String>, ModelRoundError> {
    let instructions = request
        .instructions
        .map(butler_core::public_text::trim_js_whitespace)
        .filter(|value| !value.is_empty());
    if let Some(schema) = &request.response_format {
        let schema_json = butler_core::json::stringify(&Value::Object(schema.schema.clone()))
            .map_err(|error| {
                super::invocation("prompt_schema_serialization_failed", error.to_string())
            })?;
        Ok(Some(format!(
            "{}\n\nReturn exactly one JSON object matching the following JSON Schema. Do not wrap it in Markdown or add explanatory text.\n{schema_json}",
            instructions.unwrap_or_default()
        )))
    } else {
        Ok(instructions.map(str::to_owned))
    }
}

fn schema_value(schema: &crate::models::PromptJsonSchema<'_>) -> Value {
    let mut value = Map::new();
    value.insert("name".into(), schema.name.into());
    value.insert("schema".into(), Value::Object(schema.schema.clone()));
    if let Some(strict) = schema.strict {
        value.insert("strict".into(), strict.into());
    }
    json!({"type":"json_schema","json_schema":value})
}
