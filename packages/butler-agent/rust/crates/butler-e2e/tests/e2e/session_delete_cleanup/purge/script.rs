//! A scripted model: the current request says which tools to call and what to
//! answer. Background memory calls answer from their own input.
use crate::rule_support as rules;
use butler_e2e::e2e::{
    HarnessError,
    cassette::{Cassette, ResponseRecord},
    fixtures, matching,
    provider::{is_title_request, title_response},
    scenario::{Scenario, Setup},
};
use serde_json::{Value, json};

/// The entity two chats share, so that the second is offered the first one's node.
pub(super) const SHARED: &str = "Zorblat";

fn input(request: &Value) -> Option<Value> {
    let text = request["input"]
        .as_str()
        .or_else(|| request["input"][0]["content"][0]["text"].as_str())?;
    serde_json::from_str(text).ok()
}

fn reply(item: Value) -> Option<ResponseRecord> {
    let mut item = item;
    item["id"] = json!(format!("fc_{}", uuid::Uuid::new_v4().simple()));
    if item["type"] == "function_call" {
        item["call_id"] = item["id"].clone();
    }
    item["status"] = json!("completed");
    Some(rules::response(&item))
}

fn message(text: &str) -> Option<ResponseRecord> {
    reply(json!({"type":"message","role":"assistant",
        "content":[{"type":"output_text","text":text,"annotations":[]}]}))
}

/// Binds every entity to the first candidate offered for it.
fn bind(input: &Value) -> Option<ResponseRecord> {
    let decisions: Vec<Value> = input["targets"]
        .as_array()?
        .iter()
        .map(
            |target| match target["candidates"].as_array().and_then(|all| all.first()) {
                Some(candidate) => {
                    json!({"target":target["target"],"candidate":candidate["ref"],"span":null,
                "support":[target["evidence"][0],candidate["evidence"][0]]})
                }
                None => {
                    json!({"target":target["target"],"candidate":null,"span":null,"support":[]})
                }
            },
        )
        .collect();
    message(&json!({"decisions":decisions}).to_string())
}

fn chat(request: &Value) -> Option<ResponseRecord> {
    if is_title_request(request) {
        return Some(title_response("A Concise Chat Title"));
    }
    if request["instructions"]
        .as_str()
        .is_some_and(|text| text.starts_with("Compare each target only"))
    {
        return bind(&input(request)?);
    }
    if request.to_string().contains("recall_ranking") {
        return message(r#"{"ranked":[]}"#);
    }
    let key = matching::key("/responses", request, &Default::default());
    let script = key.user_request.strip_prefix("Run ").and_then(|text| {
        serde_json::Deserializer::from_str(text)
            .into_iter::<Value>()
            .next()?
            .ok()
    });
    let Some(script) = script else {
        return message("Noted.");
    };
    let done = key
        .round
        .iter()
        .filter(|kind| *kind == "function_call_output")
        .count();
    match script["steps"].get(done) {
        Some(step) => reply(json!({"type":"function_call","name":step[0],
            "arguments":step[1].to_string()})),
        None => message(script["say"].as_str().unwrap_or("Noted.")),
    }
}

/// One fact per source part, and the shared entity where a part names it.
fn meaning(request: &Value) -> ResponseRecord {
    let input = input(request).unwrap_or_default();
    let parts = input["parts"].as_array().cloned().unwrap_or_default();
    let named = parts.iter().find(|part| {
        part["text"]
            .as_str()
            .is_some_and(|text| text.contains(SHARED))
    });
    let entities: Vec<Value> = named
        .map(|part| json!({"name":SHARED,"evidence":[part["id"]]}))
        .into_iter()
        .collect();
    let items: Vec<Value> = parts
        .iter()
        .map(|part| {
            let text: String = part["text"]
                .as_str()
                .unwrap_or_default()
                .chars()
                .take(400)
                .collect();
            let subject = text.contains(SHARED).then_some(0);
            json!({"kind":"fact","subject":subject,"text":text,"evidence":[part["id"]]})
        })
        .collect();
    let output = json!({"status":"processed","entities":entities,"items":items,"attributes":[]});
    rules::response(
        &json!({"type":"message","id":"msg_purge_meaning","role":"assistant",
        "status":"completed",
        "content":[{"type":"output_text","text":output.to_string(),"annotations":[]}]}),
    )
}

/// A started agent answered by this script, with the local embedding model so
/// that memory projects text and vectors.
pub(super) async fn start(setup: Setup) -> Result<Scenario, HarnessError> {
    let s = setup.start().await?;
    s.provider()?.set_chat_responder(chat);
    s.provider()?.set_memory_responder(meaning);
    Ok(s)
}

pub(super) fn setup(name: &str) -> Result<Setup, HarnessError> {
    let mut cassette = Cassette::load("TOOL-01")?;
    cassette.exchanges.clear();
    Ok(Setup::new(name)?.stub_cassette(cassette))
}

pub(super) async fn remembering(name: &str) -> Result<Scenario, HarnessError> {
    let setup = setup(name)?;
    assert!(
        fixtures::embedding_assets(&setup.sandbox.data)?,
        "local embedding assets required"
    );
    let s = start(setup).await?;
    let published = s
        .sandbox
        .data
        .join("cognition/memory/active-generation.json");
    rules::until(|| published.exists()).await;
    Ok(s)
}

/// One delivered turn that says `about`, calls `steps` and answers `say`.
pub(super) async fn run(
    s: &Scenario,
    chat: &str,
    about: &str,
    steps: Value,
    say: &str,
) -> Result<String, HarnessError> {
    let script = json!({"about":about,"steps":steps,"say":say});
    let (id, turn) = s.turn(chat, &format!("Run {script}")).await?;
    assert_eq!(
        turn["state"],
        "delivered",
        "{turn}; misses={:?}",
        s.provider()?.misses()
    );
    Ok(id)
}

/// A delivered turn with a plain message.
pub(super) async fn say(s: &Scenario, chat: &str, text: &str) -> Result<(), HarnessError> {
    let (_, turn) = s.turn(chat, text).await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    Ok(())
}

pub(super) fn instruction(text: &str, duration: &str, replaces: bool) -> Value {
    let mut args = json!({"kind":"instruction","text":text,"source":"user","duration":duration});
    if replaces {
        args["replaces"] = json!("{{TARGET}}");
    }
    json!([["update_explicit_memory", args]])
}

/// Waits until the active rule holds `text` for `duration`; returns its row.
pub(super) async fn saved(s: &Scenario, text: &str, duration: &str) -> Value {
    let data = &s.sandbox.data;
    // The text file is written before the manifest: match the duration too, so
    // that a correction is never read with the row it replaces.
    let holding = || {
        rules::active_rules(data).into_iter().find(|row| {
            let record = row["record_id"].as_str().unwrap_or_default();
            std::fs::read_to_string(data.join(format!("cognition/memory/rules/{record}.md")))
                .is_ok_and(|body| body == text && row["duration"] == duration)
        })
    };
    rules::until(|| holding().is_some()).await;
    holding().unwrap_or_default()
}

/// Saves an instruction in `chat` and waits for it and its memory projection.
pub(super) async fn instruct(
    s: &Scenario,
    chat: &str,
    text: &str,
    duration: &str,
) -> Result<(), HarnessError> {
    run(s, chat, text, instruction(text, duration, false), "Saved.").await?;
    let row = saved(s, text, duration).await;
    // A rule for one chat stays in the rule files and is not projected to memory.
    if duration != "this chat" {
        rules::projection(&s.sandbox.data, &row).await;
    }
    Ok(())
}

/// A turn that replaces the instruction saved in `chat` as `old_text`; returns
/// the row of its replacement.
pub(super) async fn correct(
    s: &Scenario,
    chat: &str,
    old_text: &str,
    old_duration: &str,
    text: &str,
    duration: &str,
) -> Result<Value, HarnessError> {
    let old = saved(s, old_text, old_duration).await;
    let handle = old["handle"].as_str().unwrap_or_default().to_owned();
    s.provider()?.add_placeholder("TARGET", handle);
    run(s, chat, text, instruction(text, duration, true), "Saved.").await?;
    Ok(saved(s, text, duration).await)
}
