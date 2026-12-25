//! The scripted model: makes the one tool call the request names.
use butler_e2e::e2e::{
    cassette::ResponseRecord, chatgpt_wire::functions, provider::is_title_request,
    scenario::Scenario,
};
use serde_json::{Value, json};

use crate::{access_tiers::stub::call, browser_usage::stub::response, connectors::stub::find_spec};

pub(crate) fn respond(body: &Value) -> Option<ResponseRecord> {
    if is_title_request(body) {
        return None;
    }
    let item = answered_spec(&body["input"])
        .or_else(|| find_spec(&body["input"]))
        .and_then(|spec| next_call(body, &spec))
        .unwrap_or_else(|| {
            json!({"type":"message","id":"msg_done","role":"assistant","status":"completed",
                "content":[{"type":"output_text","text":"Checked.","annotations":[]}]})
        });
    Some(response(&item))
}

/// A later answer reaches the model as JSON inside the message, so a call typed
/// as the custom answer is escaped once.
fn answered_spec(input: &Value) -> Option<Value> {
    let request = input
        .as_array()?
        .iter()
        .rfind(|item| item["role"] == "user")?;
    let text = request["content"][0]["text"].as_str()?;
    let quoted = &text[text.rfind("\"fixture-call:")?..];
    let answer: String = serde_json::Deserializer::from_str(quoted)
        .into_iter()
        .next()?
        .ok()?;
    find_spec(&Value::String(answer))
}

/// The JSON output of the tool call `id`.
pub(crate) fn result(s: &Scenario, id: &str) -> Value {
    s.provider()
        .expect("scenario provider")
        .requests()
        .iter()
        .find_map(|body| output(body, id))
        .unwrap_or_else(|| panic!("no function_call_output for call {id}"))
}

/// `None` once the call has its output. A `first` spec is called before it.
pub(crate) fn next_call(body: &Value, spec: &Value) -> Option<Value> {
    if let Some(first) = spec.get("first").and_then(|first| next_call(body, first)) {
        return Some(first);
    }
    let id = spec["id"].as_str()?;
    let name = spec["name"].as_str()?;
    if output(body, id).is_some() {
        return None;
    }
    if functions(body).any(|tool| tool["name"] == name) {
        return Some(call(id, name, &spec["arguments"]));
    }
    let native_id = format!("native:{name}");
    let describe = format!("describe-{id}");
    Some(if output(body, &describe).is_none() {
        call(&describe, "tool_describe", &json!({"ids":[native_id]}))
    } else {
        call(
            id,
            "tool_call",
            &json!({"id":native_id,"arguments":spec["arguments"]}),
        )
    })
}

pub(crate) fn output(body: &Value, id: &str) -> Option<Value> {
    let output = body["input"]
        .as_array()?
        .iter()
        .find(|item| item["type"] == "function_call_output" && item["call_id"] == id)?;
    serde_json::from_str(output["output"].as_str()?).ok()
}
