//! The scripted model of plan mode: writes proposals and carries accepted ones out.
use butler_e2e::e2e::{
    cassette::{Chunk, ResponseRecord},
    matching::request_start,
    provider::is_title_request,
};
use serde_json::{Value, json};

use super::ACCEPTED_HEADING;
use crate::{access_tiers::stub::call, manage_chats::stub as tools};

/// `fixture-plan:{"title","text","one_round"}` in the request: mark the reply
/// (when there is a title) and write `text`, in one round or two; with `rounds`,
/// each `{"say","calls"}` is one round. A turn that
/// carries an accepted proposal makes the `fixture-call:` the proposal names.
/// A Steward closes its own Work; anything else is the one-call model of
/// `manage_chats`.
pub(crate) fn respond(body: &Value) -> Option<ResponseRecord> {
    if is_title_request(body) {
        return None;
    }
    if is_steward(body) {
        return Some(response(&[steward(body)]));
    }
    if let Some(spec) = spec_after(body, "fixture-plan:", false) {
        return Some(response(&proposal(body, &spec)));
    }
    if let Some(spec) = spec_after(body, "fixture-call:", true) {
        let item = tools::next_call(body, &spec).unwrap_or_else(|| message("Checked."));
        return Some(response(&[item]));
    }
    tools::respond(body)
}

/// The request is a Steward's packet, which quotes the user's words.
fn is_steward(body: &Value) -> bool {
    body["input"].as_array().is_some_and(|items| {
        items.iter().any(|item| {
            item["content"][0]["text"].as_str().is_some_and(|text| {
                request_start(text).is_some_and(|at| text[at..].starts_with("role: steward"))
            })
        })
    })
}

/// Plan, review and close the Work, then report.
fn steward(body: &Value) -> Value {
    let work = body["input"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item["output"].as_str())
        .filter_map(|output| serde_json::from_str::<Value>(output).ok())
        .find_map(|output| output.pointer("/output/work/work_id").cloned())
        .unwrap_or_default();
    let plan = json!({"id":"steward-plan","name":"replace_work_plan","arguments":{
        "objective":"Survey","execution_mode":"direct",
        "actions":[{"action_key":"survey","description":"Survey","dependency_keys":[]}],
        "checks":["Surveyed"]}});
    let review = json!({"id":"steward-review","name":"record_work_review","first":plan,
        "arguments":{"subject":"plan","verdict":"accept","summary":"Ready"}});
    let close = json!({"id":"steward-close","name":"record_work_disposition","first":review,
        "arguments":{"work_id":work,"disposition":"completed","summary":"Surveyed.",
            "action_updates":[{"action_key":"survey","status":"done"}],
            "remaining_actions":[],"followups":[]}});
    tools::next_call(body, &close).unwrap_or_else(|| message("Surveyed."))
}

/// The JSON after `marker`: in the current request, or in its accepted proposal.
fn spec_after(body: &Value, marker: &str, accepted: bool) -> Option<Value> {
    let text = body["input"]
        .as_array()?
        .iter()
        .rev()
        .filter(|item| item["role"] == "user")
        .filter_map(|item| item["content"][0]["text"].as_str())
        .find(|text| request_start(text).is_some())?;
    let carried;
    let part = if accepted {
        carried = accepted_in(text)?;
        carried["text"].as_str()?
    } else {
        &text[request_start(text)?..]
    };
    let (_, tail) = part.split_once(marker)?;
    serde_json::Deserializer::from_str(tail)
        .into_iter::<Value>()
        .next()?
        .ok()
}

/// The accepted proposal quoted as JSON in its prompt section.
pub(super) fn accepted_in(text: &str) -> Option<Value> {
    let section = &text[text.find(ACCEPTED_HEADING)?..];
    let quoted = section.lines().find(|line| line.starts_with('{'))?;
    serde_json::from_str(quoted).ok()
}

/// The first round with a call still unanswered, else the last one.
fn scripted(body: &Value, rounds: &[Value]) -> Vec<Value> {
    let calls = |round: &Value| round["calls"].as_array().cloned().unwrap_or_default();
    let open = |round: &&Value| {
        calls(round)
            .iter()
            .any(|c| tools::output(body, c["id"].as_str().unwrap()).is_none())
    };
    let round = rounds.iter().find(open).or(rounds.last()).unwrap();
    let said = round["say"].as_str().map(message);
    let made = calls(round).into_iter().map(|c| {
        let (id, name) = (c["id"].as_str().unwrap(), c["name"].as_str().unwrap());
        call(id, name, &c["arguments"])
    });
    said.into_iter().chain(made).collect()
}

/// The items of the next round of a planned reply.
fn proposal(body: &Value, spec: &Value) -> Vec<Value> {
    if let Some(rounds) = spec["rounds"].as_array() {
        return scripted(body, rounds);
    }
    let text = spec["text"].as_str().unwrap_or("Here is the answer.");
    let Some(title) = spec["title"].as_str() else {
        return vec![message(text)];
    };
    let id = format!("mark-{title}");
    let mark = call(&id, "propose_plan", &json!({"title":title}));
    match (
        tools::output(body, &id).is_some(),
        spec["one_round"] == true,
    ) {
        (false, true) => vec![message(text), mark],
        (false, false) => vec![mark],
        // The text already came beside the call.
        (true, true) => vec![message("")],
        (true, false) => vec![message(text)],
    }
}

fn message(text: &str) -> Value {
    json!({"type":"message","id":"msg_plan","role":"assistant","status":"completed",
        "content":[{"type":"output_text","text":text,"annotations":[]}]})
}

/// One provider response holding `items` in order.
fn response(items: &[Value]) -> ResponseRecord {
    let mut events = vec![
        json!({"type":"response.created","response":{"id":"resp_plan","status":"in_progress","output":[]}}),
    ];
    for (index, item) in items.iter().enumerate() {
        events.push(json!({"type":"response.output_item.added","output_index":index,"item":item}));
        if item["type"] == "function_call" {
            events.push(json!({"type":"response.function_call_arguments.delta","item_id":item["id"],"output_index":index,"delta":item["arguments"]}));
            events.push(json!({"type":"response.function_call_arguments.done","item_id":item["id"],"output_index":index,"arguments":item["arguments"]}));
        } else {
            events.push(json!({"type":"response.output_text.delta","item_id":item["id"],"output_index":index,"content_index":0,"delta":item["content"][0]["text"]}));
        }
        events.push(json!({"type":"response.output_item.done","output_index":index,"item":item}));
    }
    events.push(json!({"type":"response.completed","response":{"id":"resp_plan","object":"response","status":"completed",
        "model":"gpt-6-luna","output":items,"usage":{"input_tokens":100,"output_tokens":20,"total_tokens":120}}}));
    let chunks = events.into_iter().enumerate().map(|(i, mut event)| {
        event["sequence_number"] = json!(i);
        let kind = event["type"].as_str().unwrap().to_owned();
        Chunk {
            delay_ms: 0,
            text: format!("event: {kind}\ndata: {event}\n\n"),
        }
    });
    ResponseRecord {
        status: 200,
        headers: vec![],
        chunks: chunks.collect(),
    }
}
