use serde_json::{Map, Value};

use butler_turn::btcc::{
    ModelRoundMessage, ModelRoundRequest, ModelRoundResult, ModelRoundRole, ModelRoundToolCall,
    ProviderIdentity,
};

use super::continuation::LegacyProjection;
use super::serialize::Carrier;

pub(super) fn decode(
    response: Value,
    provider: &str,
    configured_model: &str,
    carrier: Carrier,
    round_index: u32,
    request: &ModelRoundRequest<'_>,
    legacy_projection: Option<LegacyProjection>,
) -> ModelRoundResult {
    let (mut text, mut calls, provider_data, usage, reported) = match carrier {
        Carrier::Responses => responses::decode(&response, configured_model, provider, round_index),
        Carrier::Anthropic => anthropic(&response, configured_model),
        Carrier::Gemini => gemini(&response, configured_model, round_index),
        Carrier::Chat { .. } => chat(&response, configured_model),
    };
    let usage = usage.map(|usage| with_usage_details(usage, &response));
    let (text_tool_call_names, replayed) =
        answer_text(&response, provider, carrier, request, &mut text, &mut calls);
    let continuation_text = text.clone();
    text = text.and_then(nonempty);
    let stop = stop::classify(&response, carrier, text.is_some() || !calls.is_empty());
    let output_truncated = stop == butler_turn::btcc::ModelStop::Truncated;
    if output_truncated {
        stop::mark_truncated_call(&response, carrier, &mut calls);
    }
    let identity = reported
        .filter(|value| !butler_core::public_text::trim_js_whitespace(value).is_empty())
        .map(|reported_model| ProviderIdentity {
            provider: provider.into(),
            configured_model: configured_model.into(),
            reported_model: butler_core::public_text::trim_js_whitespace(&reported_model).into(),
        });
    let assistant_message = Some(ModelRoundMessage {
        role: ModelRoundRole::Assistant,
        content: replayed
            .and_then(nonempty)
            .or_else(|| text.clone())
            .unwrap_or_default()
            .into(),
        tool_call_id: None,
        name: None,
        tool_calls: Some(calls.clone()),
        image_attachments: Vec::new(),
        provider_data,
        request_segment_kind: None,
        operation_result_reference: None,
        operation_result_call_id: None,
        continuation_item_id: request
            .bounded_continuation
            .and_then(|value| value.get("responseItemId"))
            .and_then(Value::as_str)
            .map(str::to_owned),
    });
    let mut continuation =
        (provider == "openai").then(|| openai_continuation(&response, request, legacy_projection));
    retain_rejected_text(&mut continuation, text.as_deref(), &text_tool_call_names);
    ModelRoundResult {
        stop,
        continuation_text,
        output_truncated,
        reasoning_summary: None,
        nonfinal: nonfinal(&response, carrier),
        text,
        tool_calls: calls,
        text_tool_call_names,
        assistant_message,
        continuation,
        usage,
        provider_identity: identity,
        raw: Some(response),
        accepted_checkpoint: None,
    }
}

/// Settles the answer `text` and `calls`; returns the names of tool calls
/// written as text, and the whole text when only the replayed assistant
/// message keeps it: a hosted chat answer that opens with a `<think>` block
/// answers with the text after it.
fn answer_text(
    response: &Value,
    provider: &str,
    carrier: Carrier,
    request: &ModelRoundRequest<'_>,
    text: &mut Option<String>,
    calls: &mut Vec<ModelRoundToolCall>,
) -> (Vec<String>, Option<String>) {
    if provider == "local" {
        let (local_text, local_calls, names) = local::decode(response, request);
        (*text, *calls) = (local_text, local_calls);
        return (names, None);
    }
    let mut replayed = None;
    if matches!(carrier, Carrier::Chat { .. })
        && let Some((_, answer)) = text
            .as_deref()
            .and_then(crate::models::reasoning_text::leading_think)
    {
        let answer = answer.to_owned();
        replayed = text.replace(answer);
    }
    let names = match text.as_deref() {
        Some(text) if calls.is_empty() => local::rejected_text_calls(text, request),
        _ => Vec::new(),
    };
    (names, replayed)
}

/// Normalize provider message semantics before the general turn loop sees them.
fn nonfinal(response: &Value, carrier: Carrier) -> bool {
    match carrier {
        Carrier::Responses => response
            .get("output")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .rfind(|item| item.get("type").and_then(Value::as_str) == Some("message"))
            .is_some_and(|item| item.get("phase").and_then(Value::as_str) == Some("commentary")),
        Carrier::Chat { .. } => response
            .pointer("/choices/0/message/channel")
            .and_then(Value::as_str)
            .is_some_and(|channel| matches!(channel, "analysis" | "commentary")),
        Carrier::Anthropic | Carrier::Gemini => false,
    }
}

fn retain_rejected_text(continuation: &mut Option<Value>, text: Option<&str>, names: &[String]) {
    if names.is_empty() {
        return;
    }
    if let Some(items) = continuation
        .as_mut()
        .and_then(|value| value.get_mut("statelessInput"))
        .and_then(Value::as_array_mut)
        && let Some(text) = text
    {
        // Codex stateless replay must retain the rejected assistant attempt too.
        // Stateful Responses already retains it through previous_response_id.
        items.push(
            serde_json::json!({"role":"assistant","content":[{"type":"output_text","text":text}]}),
        );
    }
}

fn openai_continuation(
    response: &Value,
    request: &ModelRoundRequest<'_>,
    legacy_projection: Option<LegacyProjection>,
) -> Value {
    let mut output = Map::new();
    output.insert("provider".into(), "openai".into());
    if let Some(digest) = request.tool_surface_digest {
        output.insert("toolSurfaceDigest".into(), digest.into());
    }
    output.insert(
        "responseId".into(),
        response
            .get("id")
            .cloned()
            .unwrap_or(Value::String(String::new())),
    );
    if let Some(bounded) = request.bounded_continuation {
        if let Some(ordinal) = bounded
            .get("responseItemId")
            .and_then(Value::as_str)
            .and_then(turn_item_ordinal)
        {
            output.insert("deliveredThroughOrdinal".into(), ordinal.into());
        }
        if let Some(value) = bounded.get("contextProjection") {
            output.insert("contextProjection".into(), value.clone());
        }
    } else {
        let (stateless, tool_messages, user_messages) = if let Some(projection) = legacy_projection
        {
            super::continuation::successful(projection, response)
        } else {
            let mut stateless = super::serialize::bounded_items(
                request.messages,
                super::serialize::prompt_split(request),
            );
            if let Some(items) = response.get("output").and_then(Value::as_array) {
                stateless.extend(
                    items
                        .iter()
                        .filter(|item| {
                            item.get("type").and_then(Value::as_str) == Some("function_call")
                        })
                        .cloned()
                        .map(super::chatgpt_plan::history),
                );
            }
            let tools = request
                .messages
                .iter()
                .filter(|message| message.role == ModelRoundRole::Tool)
                .count() as u64;
            let users = request
                .messages
                .iter()
                .filter(|message| message.role == ModelRoundRole::User)
                .count() as u64;
            (stateless, tools, users)
        };
        output.insert(
            "sent".into(),
            serde_json::json!({"toolMessages":tool_messages,"userMessages":user_messages}),
        );
        output.insert("statelessInput".into(), Value::Array(stateless));
    }
    Value::Object(output)
}

fn turn_item_ordinal(value: &str) -> Option<u64> {
    let value = value.strip_prefix("turn-item-")?;
    if value.len() > 7 || (value.len() > 1 && value.starts_with('0')) {
        return None;
    }
    value
        .parse::<u64>()
        .ok()
        .filter(|value| *value <= 1_000_000)
}

fn anthropic(value: &Value, model: &str) -> Fields {
    let content = value
        .get("content")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let text = content
        .iter()
        .filter(|item| item.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|item| item.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n");
    let calls = content
        .iter()
        .filter(|item| item.get("type").and_then(Value::as_str) == Some("tool_use"))
        .enumerate()
        .filter_map(|(index, item)| {
            call(item.get("id"), item.get("name"), item.get("input"), index)
        })
        .collect();
    (
        join_text(text),
        calls,
        Some(Value::Array(anthropic_history::normalize(content))),
        provider_usage(
            model,
            number(value.pointer("/usage/input_tokens")).map(|input| {
                input
                    + number(value.pointer("/usage/cache_read_input_tokens")).unwrap_or(0.0)
                    + number(value.pointer("/usage/cache_creation_input_tokens")).unwrap_or(0.0)
            }),
            number(value.pointer("/usage/cache_read_input_tokens")).unwrap_or(0.0),
            number(value.pointer("/usage/output_tokens")).unwrap_or(0.0),
            None,
        ),
        value
            .get("model")
            .and_then(Value::as_str)
            .map(str::to_owned),
    )
}

fn gemini(value: &Value, model: &str, round: u32) -> Fields {
    let parts = value
        .pointer("/candidates/0/content/parts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let text = parts
        .iter()
        .filter(|item| item.get("thought").and_then(Value::as_bool) != Some(true))
        .filter_map(|item| item.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n");
    let calls = parts
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            let function = item.get("functionCall")?;
            let name = function.get("name")?.as_str()?;
            let id = Value::String(crate::models::stream_event::gemini_call_id(
                round, index, name,
            ));
            call(
                Some(&id),
                Some(&Value::String(name.into())),
                function.get("args"),
                index,
            )
        })
        .collect();
    let reported = value
        .get("modelVersion")
        .or_else(|| value.get("model"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    (
        join_text(text),
        calls,
        Some(Value::Array(parts)),
        provider_usage(
            model,
            number(value.pointer("/usageMetadata/promptTokenCount")),
            number(value.pointer("/usageMetadata/cachedContentTokenCount")).unwrap_or(0.0),
            number(value.pointer("/usageMetadata/candidatesTokenCount")).unwrap_or(0.0)
                + number(value.pointer("/usageMetadata/thoughtsTokenCount")).unwrap_or(0.0),
            number(value.pointer("/usageMetadata/totalTokenCount")),
        ),
        reported,
    )
}

fn chat(value: &Value, model: &str) -> Fields {
    let message = value
        .pointer("/choices/0/message")
        .cloned()
        .unwrap_or_else(|| Value::Object(Map::new()));
    let text = message
        .get("content")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .and_then(join_text);
    let calls = message
        .get("tool_calls")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(index, item)| {
            call(
                item.get("id"),
                item.pointer("/function/name"),
                item.pointer("/function/arguments"),
                index,
            )
        })
        .collect();
    (
        text,
        calls,
        Some(message),
        provider_usage(
            model,
            number(value.pointer("/usage/prompt_tokens"))
                .or_else(|| number(value.pointer("/usage/input_tokens"))),
            number(value.pointer("/usage/prompt_tokens_details/cached_tokens"))
                .or_else(|| number(value.pointer("/usage/input_tokens_details/cached_tokens")))
                .or_else(|| number(value.pointer("/usage/prompt_cache_hit_tokens")))
                .unwrap_or(0.0),
            number(value.pointer("/usage/completion_tokens"))
                .or_else(|| number(value.pointer("/usage/output_tokens")))
                .unwrap_or(0.0),
            number(value.pointer("/usage/total_tokens")),
        ),
        value
            .get("model")
            .and_then(Value::as_str)
            .map(str::to_owned),
    )
}

type Fields = (
    Option<String>,
    Vec<ModelRoundToolCall>,
    Option<Value>,
    Option<Value>,
    Option<String>,
);
pub(super) fn nonempty(value: String) -> Option<String> {
    join_text(value).map(|text| butler_core::public_text::trim_js_whitespace(&text).to_owned())
}

fn join_text(value: String) -> Option<String> {
    if butler_core::public_text::trim_js_whitespace(&value).is_empty() {
        return None;
    }
    let lower = value.to_ascii_lowercase();
    let open = "<butler_final_answer>";
    let close = "</butler_final_answer>";
    if let Some(start) = lower.rfind(open) {
        let body = &value[start + open.len()..];
        let end = body.to_ascii_lowercase().find(close).unwrap_or(body.len());
        let selected = butler_core::public_text::trim_js_whitespace(&body[..end]);
        if !selected.is_empty() {
            return Some(selected.to_owned());
        }
    }
    Some(value)
}

/// Reasoning (thinking) tokens a response reported, a subset of its output
/// tokens: Responses `output_tokens_details`, Chat `completion_tokens_details`,
/// Gemini `thoughtsTokenCount`. Anthropic reports none separately.
pub(super) fn reasoning_tokens(response: &Value) -> Option<f64> {
    number(response.pointer("/usage/output_tokens_details/reasoning_tokens"))
        .or_else(|| number(response.pointer("/usage/completion_tokens_details/reasoning_tokens")))
        .or_else(|| number(response.pointer("/usageMetadata/thoughtsTokenCount")))
}

/// Prompt tokens a response wrote to the provider cache: Anthropic
/// `cache_creation_input_tokens`, OpenAI `*_tokens_details.cache_write_tokens`.
pub(super) fn cache_write_tokens(response: &Value) -> Option<f64> {
    number(response.pointer("/usage/cache_creation_input_tokens"))
        .or_else(|| number(response.pointer("/usage/prompt_tokens_details/created_cache_tokens")))
        .or_else(|| number(response.pointer("/usage/input_tokens_details/cache_write_tokens")))
        .or_else(|| number(response.pointer("/usage/prompt_tokens_details/cache_write_tokens")))
}

/// The part of the cache writes Anthropic stored with a 1-hour lifetime.
pub(super) fn cache_write_1h_tokens(response: &Value) -> Option<f64> {
    number(response.pointer("/usage/cache_creation/ephemeral_1h_input_tokens"))
}

/// Adds reasoning and cache-write counts to the round's usage report.
fn with_usage_details(mut usage: Value, response: &Value) -> Value {
    let Some(fields) = usage.as_object_mut() else {
        return usage;
    };
    for (key, tokens) in [
        ("reasoningTokens", reasoning_tokens(response)),
        ("cacheWriteTokens", cache_write_tokens(response)),
        ("cacheWrite1hTokens", cache_write_1h_tokens(response)),
    ] {
        if let Some(tokens) = tokens {
            fields.insert(key.into(), tokens.into());
        }
    }
    usage
}

fn number(value: Option<&Value>) -> Option<f64> {
    value
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
}

fn provider_usage(
    model: &str,
    prompt: Option<f64>,
    cached: f64,
    output: f64,
    total: Option<f64>,
) -> Option<Value> {
    let total = total.or_else(|| prompt.map(|prompt| prompt + output));
    if prompt.is_none() && total.is_none() {
        return None;
    }
    Some(
        serde_json::json!({"model":model,"promptTokens":prompt,"cachedTokens":cached,"totalTokens":total,"outputTokens":output}),
    )
}

fn openai_usage(value: &Value, model: &str, round: u32) -> Option<Value> {
    let prompt = number(value.pointer("/usage/input_tokens"))
        .or_else(|| number(value.pointer("/usage/prompt_tokens")));
    let total = number(value.pointer("/usage/total_tokens"));
    let cached = number(value.pointer("/usage/prompt_tokens_details/cached_tokens"))
        .or_else(|| number(value.pointer("/usage/input_tokens_details/cached_tokens")))
        .or_else(|| number(value.pointer("/usage/prompt_cache_hit_tokens")));
    let cache_write = number(value.pointer("/usage/prompt_tokens_details/cache_write_tokens"))
        .or_else(|| number(value.pointer("/usage/input_tokens_details/cache_write_tokens")));
    if prompt.is_none() && total.is_none() && cached.is_none() && cache_write.is_none() {
        return None;
    }
    let output = match (total, prompt) {
        (Some(total), Some(prompt)) => (total - prompt).max(0.0),
        _ => 0.0,
    };
    Some(
        serde_json::json!({"model":model,"promptTokens":prompt,"cachedTokens":cached.unwrap_or(0.0),"totalTokens":total,"outputTokens":output,"roundIndex":round}),
    )
}
mod local;

mod anthropic_history;

mod call;
mod responses;
pub(super) mod stop;
use call::call;
