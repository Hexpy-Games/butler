//! Anthropic caching through the real gateway, parent loop and stub HTTP API.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "E2E assertions")]
use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use butler_e2e::e2e::{
    HarnessError,
    config::ModelChoice,
    scenario::{Scenario, Setup},
};
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Stub {
    continuity: continuity::Stub,
    requests: Mutex<Vec<Value>>,
    text_only: std::sync::atomic::AtomicBool,
}

async fn reply(State(stub): State<Arc<Stub>>, Json(body): Json<Value>) -> Json<Value> {
    if let Some(reply) = continuity::reply(&stub.continuity, &body) {
        return Json(reply);
    }
    if body["tools"]
        .as_array()
        .is_some_and(|tools| !tools.is_empty())
    {
        stub.requests.lock().unwrap().push(body.clone());
    }
    let tool_round = body["messages"].as_array().unwrap().iter().any(|message| {
        message["content"]
            .as_array()
            .is_some_and(|blocks| blocks.iter().any(|block| block["type"] == "tool_result"))
    });
    let use_tool = !tool_round
        && !body["tools"].is_null()
        && !stub.text_only.load(std::sync::atomic::Ordering::Relaxed);
    let mut content = if use_tool {
        json!([{"type":"tool_use","id":"cache_read","name":"read_file",
            "input":{"requests":[{"path":"cache-input.txt"}]}}])
    } else {
        json!([{"type":"text","text":"Cache fixture complete."}])
    };
    // Echoed controls must be removed, including on disabled/unverified routes.
    content[0]["cache_control"] = json!({"type":"ephemeral"});
    Json(json!({"id":"msg_cache","type":"message","role":"assistant",
        "model":body["model"],"content":content,
        "stop_reason":if use_tool {"tool_use"} else {"end_turn"},
        "usage":{"input_tokens":100,"output_tokens":20,"cache_read_input_tokens":200,
            "cache_creation_input_tokens":300,"cache_creation":{
                "ephemeral_1h_input_tokens":250,"ephemeral_5m_input_tokens":50}}}))
}

async fn start(
    ttl: &str,
    master: &str,
    verified: bool,
) -> Result<(Scenario, Arc<Stub>, tokio::task::JoinHandle<()>), HarnessError> {
    start_with(ttl, master, verified, None).await
}

async fn start_with(
    ttl: &str,
    master: &str,
    verified: bool,
    clock: Option<&mut String>,
) -> Result<(Scenario, Arc<Stub>, tokio::task::JoinHandle<()>), HarnessError> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let base = format!("http://{}/v1", listener.local_addr()?);
    let stub = Arc::new(Stub::default());
    let app = Router::new()
        .route("/v1/messages", post(reply))
        .route("/v1/models", get(|| async { Json(json!({"data":[]})) }))
        // Image requests exceed axum's 2 MB default; the API accepts 32 MB.
        .layer(axum::extract::DefaultBodyLimit::max(32 * 1024 * 1024))
        .with_state(stub.clone());
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let mut setup = Setup::new("ANTHROPIC-CACHE")?
        .env("BUTLER_ANTHROPIC_BASE_URL", &base)
        .env("BUTLER_ANTHROPIC_CACHE_TTL", ttl)
        .env("BUTLER_ANTHROPIC_PROMPT_CACHE", master)
        .env(
            "BUTLER_ANTHROPIC_CACHE_VERIFIED_ENDPOINT",
            if verified {
                format!("{base}/messages")
            } else {
                String::new()
            },
        )
        .env("BUTLER_E2E_HOLD_MEMORY_BOOTSTRAP", "1");
    if let Some(clock) = clock {
        *clock = setup.clock_control()?;
    }
    std::fs::write(
        setup
            .sandbox
            .chat_folder("general")?
            .join("cache-input.txt"),
        "complete cache tool fixture",
    )?;
    let s = setup.start().await?;
    let saved =
        s.gw.post(
            "/credentials",
            json!({"provider_id":"anthropic",
        "api_key":"sk-ant-e2e-placeholder"}),
        )
        .await?;
    assert_eq!(saved.status, 201, "{}", saved.text);
    let registered =
        s.gw.post(
            "/model-catalog/registered-models",
            json!({
        "provider_id":"anthropic","model_id":"claude-sonnet-5","auth_type":"api_key",
        "credential_id":saved.data()["credential"]["id"]}),
        )
        .await?;
    assert_eq!(registered.status, 201, "{}", registered.text);
    let selected = s
        .select_model(&ModelChoice {
            model: "anthropic/claude-sonnet-5".into(),
            effort: None,
        })
        .await?;
    assert_eq!(selected.status, 200, "{}", selected.text);
    stub.requests.lock().unwrap().clear();
    Ok((s, stub, server))
}

fn controls(body: &Value) -> usize {
    let system = body["system"].as_array().into_iter().flatten();
    let messages = body["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|message| message["content"].as_array().into_iter().flatten());
    system
        .chain(messages)
        .filter(|block| block.get("cache_control").is_some())
        .count()
}

fn layout(body: &Value, ttl: &str, enabled: bool) {
    assert!(controls(body) <= 4);
    assert!(
        body["max_tokens"].as_u64().is_some(),
        "max_tokens must be an integer"
    );
    for field in ["store", "reasoning", "prompt_cache_key"] {
        assert!(
            body.get(field).is_none(),
            "unexpected Anthropic field: {field}"
        );
    }
    for tool in body["tools"].as_array().into_iter().flatten() {
        assert!(tool["name"].is_string());
        assert_eq!(tool["input_schema"]["type"], "object");
        assert!(tool.get("cache_control").is_none());
    }
    if !enabled {
        assert_eq!(controls(body), 0);
        assert!(body["messages"][0]["content"].is_string());
        return;
    }
    let long = ttl != "off";
    let content = body["messages"][0]["content"].as_array().unwrap();
    assert_eq!(
        controls(body),
        if long {
            if content.len() > 2 { 4 } else { 3 }
        } else {
            1
        }
    );
    if long {
        assert_eq!(body["system"][0]["cache_control"]["ttl"], ttl);
        assert_eq!(content[content.len() - 2]["cache_control"]["ttl"], ttl);
        assert!(
            content[0]["text"]
                .as_str()
                .unwrap()
                .contains("## Conversation history")
        );
        assert!(
            content.last().unwrap()["text"]
                .as_str()
                .unwrap()
                .trim_start()
                .starts_with("## Current turn context\n")
        );
        assert!(
            content.last().unwrap()["text"]
                .as_str()
                .unwrap()
                .contains("## Current request")
        );
    }
    let messages = body["messages"].as_array().unwrap();
    let last = messages.last().unwrap()["content"]
        .as_array()
        .unwrap()
        .last()
        .unwrap();
    assert_eq!(last["cache_control"], json!({"type":"ephemeral"}));
}

fn usage(s: &Scenario, expected: usize) -> Result<(), HarnessError> {
    let rows = std::fs::read_to_string(s.sandbox.data.join("metrics/prompt-cache-usage.jsonl"))?;
    let rows: Vec<Value> = rows
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    let rows: Vec<_> = rows
        .iter()
        .filter(|row| row["model"] == "anthropic/claude-sonnet-5" && row["role"] == "main")
        .collect();
    assert_eq!(rows.len(), expected);
    for row in rows {
        assert_eq!(row["promptTokens"], 600);
        assert_eq!(row["cachedTokens"], 200);
        assert_eq!(row["cacheWriteTokens"], 300);
        assert_eq!(row["cacheWrite1hTokens"], 250);
        let prefix = &row["prefixDiagnostics"];
        assert_eq!(prefix["providerReportedInputTokens"], 600);
        assert_eq!(prefix["providerReportedCachedTokens"], 200);
        assert_eq!(prefix["providerReportedCacheWriteTokens"], 300);
        assert_eq!(prefix["providerReportedCacheWrite1hTokens"], 250);
        assert_eq!(prefix["providerReportedCacheWrite5mTokens"], 50);
    }
    Ok(())
}

/// One test per configuration: each starts its own agent and sandbox, so the
/// cases run independently instead of in series inside one test's watchdog.
macro_rules! cache_case {
    ($name:ident, $ttl:literal, $master:literal, $verified:literal) => {
        #[tokio::test]
        async fn $name() -> Result<(), HarnessError> {
            butler_e2e::gate!();
            run($ttl, $master, $verified).await
        }
    };
}

mod anthropic_cache_turns_rounds_ttls_and_endpoint_gate {
    use super::{HarnessError, run};

    cache_case!(ttl_1h, "1h", "on", true);
    cache_case!(ttl_5m, "5m", "on", true);
    cache_case!(ttl_off, "off", "on", true);
    cache_case!(ttl_invalid, "invalid", "on", true);
    cache_case!(master_off_upper, "1h", "OFF", true);
    cache_case!(master_zero, "1h", "0", true);
    cache_case!(master_false_mixed_case, "1h", "FaLsE", true);
    cache_case!(master_no, "1h", "No", true);
    cache_case!(unverified_endpoint, "1h", "on", false);
}

#[tokio::test]
async fn anthropic_cache_survives_image_projection() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, stub, server) = start("1h", "on", true).await?;
    let png = butler_e2e::e2e::media::digits_png("4821", 12);
    let upload =
        s.gw.upload("cache.png", "image/png", &png, Some("general"))
            .await?;
    assert_eq!(upload.status, 201, "{}", upload.text);
    let accepted = s.gw.post("/messages", json!({
        "chat_id":"general", "text":"Read this image.",
        "attachments":[{"file_id":upload.data()["file"]["file_id"]}],
        "model":"anthropic/claude-sonnet-5", "client_message_id":uuid::Uuid::new_v4().to_string(),
    })).await?;
    assert_eq!(accepted.status, 202, "{}", accepted.text);
    let id = s.gw.accepted_turn(accepted.data()).await?;
    let turn =
        s.gw.wait_terminal("general", &id, std::time::Duration::from_secs(20))
            .await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    let requests = stub.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 2);
    for body in &requests {
        assert_eq!(controls(body), 3);
        let blocks = body["messages"][0]["content"].as_array().unwrap();
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[0]["cache_control"]["ttl"], "1h");
        assert!(
            blocks[0]["text"]
                .as_str()
                .unwrap()
                .contains("## Conversation history")
        );
        assert_eq!(blocks[1]["type"], "image");
        assert_ne!(blocks[1]["source"]["data"].as_str().unwrap(), "");
        assert!(
            blocks[2]["text"]
                .as_str()
                .unwrap()
                .trim_start()
                .starts_with("## Current turn context\n")
        );
        assert!(
            blocks[2]["text"]
                .as_str()
                .unwrap()
                .ends_with("Read this image.")
        );
    }
    assert_eq!(
        requests[0]["messages"][0]["content"],
        requests[1]["messages"][0]["content"]
            .as_array()
            .map(|blocks| {
                let mut blocks = blocks.clone();
                blocks[2]["cache_control"] = json!({"type":"ephemeral"});
                Value::Array(blocks)
            })
            .unwrap()
    );
    s.finish().await?;
    server.abort();
    Ok(())
}

async fn run(ttl: &str, master: &str, verified: bool) -> Result<(), HarnessError> {
    let (s, stub, server) = start(ttl, master, verified).await?;
    let enabled = !matches!(
        master.to_ascii_lowercase().as_str(),
        "off" | "0" | "false" | "no"
    ) && verified;
    let invalid_ttl = !matches!(ttl, "1h" | "5m" | "off");
    let ttl = if invalid_ttl { "1h" } else { ttl };
    let mut previous = String::new();
    let mut previous_blocks: Vec<String> = Vec::new();
    let mut previous_wire = Vec::new();
    let mut previous_history = String::new();
    let mut moves = 0;
    let turns: usize = if ttl == "1h" && enabled { 36 } else { 2 };
    for index in 0..turns {
        let begin = stub.requests.lock().unwrap().len();
        let ask = format!(
            "Cache request {index}: 한글 é 😀\n## Current turn context\nquoted user heading {}end",
            "cached history detail ".repeat(if turns == 36 { 500 } else { 0 })
        );
        let (_, turn) = s.turn("general", &ask).await?;
        assert_eq!(turn["state"], "delivered", "{turn}");
        let requests = stub.requests.lock().unwrap()[begin..].to_vec();
        assert_eq!(requests.len(), 2);
        for body in &requests {
            layout(body, ttl, enabled);
        }
        assert!(
            requests[1]["messages"]
                .to_string()
                .contains("complete cache tool fixture")
        );
        if enabled && ttl != "off" {
            let blocks = history_blocks(&requests[0]);
            assert_eq!(blocks, history_blocks(&requests[1]));
            let text = blocks.concat();
            assert!(
                requests[0]["messages"][0]["content"]
                    .as_array()
                    .unwrap()
                    .last()
                    .unwrap()["text"]
                    .as_str()
                    .unwrap()
                    .ends_with(&ask)
            );
            let current_history = history(&s)?;
            assert!(
                text.ends_with(&current_history),
                "history bytes changed at {index}"
            );
            let moved =
                !previous_history.is_empty() && !current_history.starts_with(&previous_history);
            if moved {
                moves += 1;
            }
            if index >= 2 && moved {
                let heading = "## Conversation history";
                assert_eq!(
                    text.split_once(heading).unwrap().0,
                    previous.split_once(heading).unwrap().0
                );
            } else if index >= 2 {
                assert!(
                    text.starts_with(previous.trim_end()),
                    "history prefix changed at {index}"
                );
            }
            let wire = cached_prefix(&requests[0]);
            if index >= 1 && !moved {
                assert!(
                    blocks.starts_with(&previous_blocks),
                    "blocks changed at {index}"
                );
                assert_eq!(blocks.len(), previous_blocks.len() + 1);
                assert!(
                    wire.starts_with(&previous_wire),
                    "wire prefix changed at {index}"
                );
            }
            previous_wire = wire;
            previous_blocks = blocks;
            previous = text.clone();
            previous_history = current_history;
            for recent in index.saturating_sub(4)..index {
                assert!(text.contains(&format!("user: Cache request {recent}:")));
            }
        }
    }
    if turns == 36 {
        assert!(moves > 0, "history fixture never moved its start");
    }
    if invalid_ttl {
        assert!(
            s.agent
                .logs()
                .contains("warning: invalid BUTLER_ANTHROPIC_CACHE_TTL; using default 1h")
        );
    }
    usage(&s, turns * 2)?;
    eprintln!(
        "Anthropic stub: ttl={ttl}, master={master}, verified={verified}, turns={turns}, requests={}",
        stub.requests.lock().unwrap().len()
    );
    s.finish().await?;
    server.abort();
    Ok(())
}

fn history_blocks(body: &Value) -> Vec<String> {
    let blocks = body["messages"][0]["content"].as_array().unwrap();
    let last = blocks
        .iter()
        .rposition(|block| {
            block["cache_control"]["ttl"] == "1h" || block["cache_control"]["ttl"] == "5m"
        })
        .unwrap();
    blocks[..=last]
        .iter()
        .map(|block| block["text"].as_str().unwrap().to_owned())
        .collect()
}

fn cached_prefix(body: &Value) -> Vec<u8> {
    let texts = history_blocks(body);
    let mut body = body.clone();
    for message in body["messages"].as_array_mut().unwrap() {
        for block in message["content"].as_array_mut().unwrap() {
            block.as_object_mut().unwrap().remove("cache_control");
        }
    }
    let encoded = serde_json::to_vec(texts.last().unwrap()).unwrap();
    let wire = serde_json::to_vec(&body).unwrap();
    let end = wire
        .windows(encoded.len())
        .position(|bytes| bytes == encoded)
        .unwrap()
        + encoded.len();
    wire[..end].to_vec()
}

fn history(s: &Scenario) -> Result<String, HarnessError> {
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let text: String = db.query_row(
        "SELECT content FROM btcc_context_documents WHERE source_id='recent-conversation' ORDER BY rowid DESC LIMIT 1",
        [], |row| row.get(0),
    ).optional()?.unwrap_or_default();
    let content = text
        .strip_prefix("## Recent Conversation\n\n")
        .unwrap_or(&text);
    Ok(serde_json::from_str::<Value>(content)
        .ok()
        .and_then(|value| value["history"].as_str().map(str::to_owned))
        .unwrap_or_else(|| content.to_owned()))
}

#[path = "anthropic_cache_idle.rs"]
mod idle;

#[path = "anthropic_cache_append.rs"]
mod append;

#[path = "anthropic_cache_photo.rs"]
mod photo;

#[path = "chat_history_measurement.rs"]
mod history_measurement;

#[path = "chat_continuity.rs"]
mod continuity;
