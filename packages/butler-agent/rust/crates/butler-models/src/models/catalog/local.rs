use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use url::Url;

use super::{ModelProviderMetadata, ReasoningEffort, TokenEstimatorKind, output_reserve};

const LOCAL_SOURCE: &str =
    "https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md";
/// The response time limits a Custom model may set: one second to one day.
pub const LOCAL_RESPONSE_TIMEOUT_MS: std::ops::RangeInclusive<u64> = 1_000..=86_400_000;

/// A Custom model's response time limit when `value` is a whole number of
/// milliseconds within [`LOCAL_RESPONSE_TIMEOUT_MS`].
pub fn local_response_timeout_ms(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .filter(|ms| LOCAL_RESPONSE_TIMEOUT_MS.contains(ms))
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalModelPlatform {
    LlamaCpp,
    Ollama,
    LmStudio,
    Custom,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalModelSource {
    Discovered,
    Manual,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct LocalModelConfig {
    pub provider_id: String,
    pub provider_label: String,
    pub model_id: String,
    pub model_ref: String,
    pub display_name: String,
    pub api_type: String,
    pub platform: LocalModelPlatform,
    pub server_url: String,
    pub api_base_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window_tokens: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_budget_ratio: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_input: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_discovery: Option<LocalImageDiscovery>,
    /// Replaces the global round time limit for this model's rounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response_timeout_ms: Option<u64>,
    pub token_estimator: TokenEstimatorKind,
    pub source: LocalModelSource,
    pub source_url: String,
    pub runtime_supported: bool,
    pub created_at: String,
    pub updated_at: String,
    #[serde(flatten)]
    pub extensions: Map<String, Value>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct LocalImageDiscovery {
    pub supported: bool,
    pub verified_at: String,
}

pub fn normalize_local_model_config(value: &Value, now: &str) -> Option<LocalModelConfig> {
    let input = value.as_object()?;
    let model_id = butler_core::public_text::trim_js_whitespace(input.get("model_id")?.as_str()?);
    if model_id.is_empty() {
        return None;
    }
    let (server_url, api_base_url) =
        normalize_local_server_url(input.get("server_url")?.as_str()?)?;
    let api_base_url = input
        .get("api_base_url")
        .and_then(Value::as_str)
        .filter(|value| !butler_core::public_text::trim_js_whitespace(value).is_empty())
        .and_then(normalize_local_server_url)
        .map(|(_, api_base_url)| api_base_url)
        .unwrap_or(api_base_url);
    let ratio = input
        .get("reasoning_budget_ratio")
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
        .map(|value| value.clamp(0.0, 1.0))
        .filter(|value| *value > 0.0)
        .map(|value| (value * 10_000.0).round() / 10_000.0);
    Some(LocalModelConfig {
        provider_id: "local".into(),
        provider_label: "Custom".into(),
        model_ref: input
            .get("model_ref")
            .and_then(Value::as_str)
            .filter(|value| value.starts_with("local/"))
            .map(str::to_owned)
            .unwrap_or_else(|| format!("local/{}", safe_local_model_id(model_id))),
        model_id: model_id.to_owned(),
        display_name: configured_display_name(input, model_id),
        api_type: "openai_compatible".into(),
        platform: platform(input.get("platform")),
        server_url,
        api_base_url,
        context_window_tokens: input
            .get("context_window_tokens")
            .and_then(positive_integer),
        max_output_tokens: input.get("max_output_tokens").and_then(positive_integer),
        reasoning_budget_ratio: ratio,
        image_input: input.get("image_input").and_then(Value::as_bool),
        image_discovery: input
            .get("image_discovery")
            .and_then(|value| serde_json::from_value::<LocalImageDiscovery>(value.clone()).ok())
            .filter(|result| !result.verified_at.trim().is_empty()),
        response_timeout_ms: input
            .get("response_timeout_ms")
            .and_then(local_response_timeout_ms),
        token_estimator: TokenEstimatorKind::CharacterEstimate,
        source: if input.get("source").and_then(Value::as_str) == Some("manual") {
            LocalModelSource::Manual
        } else {
            LocalModelSource::Discovered
        },
        source_url: source_url(input),
        runtime_supported: true,
        created_at: input
            .get("created_at")
            .and_then(Value::as_str)
            .unwrap_or(now)
            .into(),
        updated_at: input
            .get("updated_at")
            .and_then(Value::as_str)
            .unwrap_or(now)
            .into(),
        extensions: Map::new(),
    })
}

impl From<&LocalModelConfig> for ModelProviderMetadata {
    fn from(model: &LocalModelConfig) -> Self {
        let native = local_native_reasoning(&model.model_id);
        let budget = native
            .is_none()
            .then(|| {
                model.reasoning_budget_ratio.and_then(|ratio| {
                    let max = output_reserve(model.context_window_tokens, model.max_output_tokens)?;
                    let value = (max * ratio.min(1.0)).round();
                    (value > 0.0).then_some(value)
                })
            })
            .flatten();
        let efforts = if budget.is_some() {
            vec![ReasoningEffort::None, ReasoningEffort::High]
        } else {
            let mut efforts = vec![ReasoningEffort::Default];
            efforts.extend(native.unwrap_or_else(|| {
                vec![
                    ReasoningEffort::None,
                    ReasoningEffort::Minimal,
                    ReasoningEffort::Low,
                    ReasoningEffort::Medium,
                    ReasoningEffort::High,
                    ReasoningEffort::Xhigh,
                    ReasoningEffort::Max,
                ]
            }));
            efforts
        };
        let mut budgets = Map::new();
        if let Some(value) = budget {
            budgets.insert("high".into(), Value::from(value));
        }
        let mut metadata = ModelProviderMetadata {
            provider_id: "local".into(),
            provider_label: model.provider_label.clone(),
            model_id: model.model_id.clone(),
            model_ref: model.model_ref.clone(),
            display_name: model.display_name.clone(),
            status: "available".into(),
            context_window_tokens: model.context_window_tokens,
            max_output_tokens: model.max_output_tokens,
            default_reasoning_effort: if budget.is_some() {
                ReasoningEffort::High
            } else {
                ReasoningEffort::Default
            },
            reasoning_efforts: efforts,
            reasoning_budget_tokens: (!budgets.is_empty()).then_some(budgets),
            token_estimator: model.token_estimator,
            source_url: model.source_url.clone(),
            runtime_supported: true,
            api_type: Some(model.api_type.clone()),
            platform: Some(model.platform),
            server_url: Some(model.server_url.clone()),
            source: Some(model.source),
            local_reasoning_budget_ratio: budget
                .is_some()
                .then_some(model.reasoning_budget_ratio)
                .flatten(),
            response_timeout_ms: model.response_timeout_ms,
            ..super::lookup::blank_metadata()
        };
        super::local_image::apply(model, &mut metadata);
        metadata
    }
}

fn local_native_reasoning(model_id: &str) -> Option<Vec<ReasoningEffort>> {
    let lower = model_id.to_lowercase();
    let position = lower.find("qwen3.8")?;
    let before = position == 0 || lower.as_bytes().get(position.wrapping_sub(1)) == Some(&b'/');
    let end = position + 7;
    let after = end == lower.len() || matches!(lower.as_bytes().get(end), Some(b'-' | b':'));
    (before && after).then(|| {
        vec![
            ReasoningEffort::None,
            ReasoningEffort::Low,
            ReasoningEffort::Medium,
            ReasoningEffort::Xhigh,
        ]
    })
}

fn platform(value: Option<&Value>) -> LocalModelPlatform {
    match value.and_then(Value::as_str) {
        Some("llama_cpp") => LocalModelPlatform::LlamaCpp,
        Some("ollama") => LocalModelPlatform::Ollama,
        Some("lm_studio") => LocalModelPlatform::LmStudio,
        _ => LocalModelPlatform::Custom,
    }
}
fn positive_integer(value: &Value) -> Option<f64> {
    let value = value.as_f64()?;
    (value.is_finite() && value.trunc() > 0.0).then_some(value.trunc())
}
fn safe_local_model_id(value: &str) -> String {
    let value = butler_core::public_text::trim_js_whitespace(value);
    let trimmed = value.strip_prefix("local/").unwrap_or(value);
    let filtered = trimmed
        .chars()
        .filter(|ch| (*ch as u32) >= 32 && (*ch as u32) != 127)
        .collect::<String>()
        .replace(['/', '\\'], "-");
    let mut output = String::new();
    let mut gap = false;
    for ch in filtered.chars() {
        if js_whitespace(ch) {
            gap = true;
        } else {
            if gap && !output.is_empty() {
                output.push('-');
            }
            gap = false;
            output.push(ch);
        }
    }
    let output = output.trim_matches('/');
    if output.is_empty() {
        "local-model".into()
    } else {
        output.into()
    }
}

fn js_whitespace(ch: char) -> bool {
    matches!(ch, '\u{0009}'..='\u{000d}' | '\u{0020}' | '\u{00a0}' | '\u{1680}' |
        '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' |
        '\u{3000}' | '\u{feff}')
}
fn display_name_for_id(id: &str) -> String {
    let lower = id.to_lowercase();
    let base = [".gguf", ".bin", ".safetensors"]
        .iter()
        .find_map(|suffix| {
            lower
                .ends_with(suffix)
                .then(|| &id[..id.len() - suffix.len()])
        })
        .unwrap_or(id);
    let result = base.replace(['-', '_'], " ");
    let result = butler_core::public_text::trim_js_whitespace(&result);
    if result.is_empty() {
        id.into()
    } else {
        result.into()
    }
}

fn normalize_local_server_url(value: &str) -> Option<(String, String)> {
    let text = butler_core::public_text::trim_js_whitespace(value);
    if text.is_empty() {
        return None;
    }
    let has_scheme = text.split_once("://").is_some_and(|(scheme, _)| {
        !scheme.is_empty()
            && scheme.as_bytes()[0].is_ascii_alphabetic()
            && scheme
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'.' | b'-'))
    });
    let value = if has_scheme {
        text.to_owned()
    } else {
        format!("http://{text}")
    };
    let mut url = Url::parse(&value).ok()?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return None;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    url.set_fragment(None);
    url.set_query(None);
    let path = url.path().trim_end_matches('/').to_owned();
    url.set_path(&path);
    let server = url.as_str().trim_end_matches('/').to_owned();
    let api = if url.path().trim_matches('/').is_empty() {
        format!("{server}/v1")
    } else {
        server.clone()
    };
    Some((server, api))
}

fn source_url(input: &Map<String, Value>) -> String {
    input
        .get("source_url")
        .and_then(Value::as_str)
        .map(butler_core::public_text::trim_js_whitespace)
        .filter(|value| !value.is_empty())
        .unwrap_or(LOCAL_SOURCE)
        .into()
}

fn configured_display_name(input: &Map<String, Value>, model_id: &str) -> String {
    input
        .get("display_name")
        .and_then(Value::as_str)
        .map(butler_core::public_text::trim_js_whitespace)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| display_name_for_id(model_id))
}
