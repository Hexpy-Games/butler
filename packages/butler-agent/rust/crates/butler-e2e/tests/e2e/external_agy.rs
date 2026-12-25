//! EXT-01 to EXT-06: external Antigravity (`agy acp`) agent loop and per-turn MCP endpoint.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "E2E assertions")]

use butler_e2e::e2e::{
    HarnessError,
    binary::fixture_binary,
    config::ModelChoice,
    gateway::{tool_rows, turn_state},
    nonce,
    scenario::{Access, Scenario, Setup},
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn agy_model() -> ModelChoice {
    ModelChoice {
        model: "agy/gemini-4-neon".into(),
        effort: Some("high".into()),
    }
}

/// EXT-01: full access external turn calls `read_file` via per-turn MCP and delivers its content.
#[tokio::test]
async fn ext_01_full_access_read_file() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let secret = nonce();
    let content = format!("external-agy-marker-{secret}");
    let setup = Setup::new("EXT-01")?
        .access(Access::FullAccess)
        .without_credential()
        .model(agy_model());
    let script_path = setup.sandbox.home.join("fake-agy-script.json");
    let log_path = setup.sandbox.home.join("fake-agy-log.jsonl");
    std::fs::write(
        setup.sandbox.chat_folder("general")?.join("seed.txt"),
        &content,
    )?;
    std::fs::write(
        &script_path,
        json!([[
            {
                "call_with_token": "wrong",
                "name": "read_file",
                "arguments": { "requests": [{ "path": "seed.txt", "max_bytes": 2048 }] }
            },
            {
                "call": {
                    "name": "read_file",
                    "arguments": { "requests": [{ "path": "seed.txt", "max_bytes": 2048 }] }
                }
            },
            { "say": "Seed content: $LAST_RESULT" }
        ]])
        .to_string(),
    )?;
    let s = setup
        .env(
            "BUTLER_AGY_BIN",
            fixture_binary("fake_agy")?.to_string_lossy(),
        )
        .env("FAKE_AGY_SCRIPT", script_path.to_string_lossy())
        .env("FAKE_AGY_LOG", log_path.to_string_lossy())
        .start()
        .await?;
    let turn_id = s.gw.say_turn("general", "Read seed.txt").await?;
    let turn =
        s.gw.wait_terminal("general", &turn_id, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}\n{}", s.agent.logs());
    let messages = s.gw.messages("general").await?;
    let assistant = messages
        .iter()
        .find(|m| m["turn_id"] == turn_id && m["role"] == "assistant")
        .expect("assistant message");
    let text = assistant["text"].as_str().unwrap_or_default();
    assert!(text.contains(&content), "assistant text: {text}");
    let rows = tool_rows(&messages, &turn_id);
    let read = rows
        .iter()
        .find(|row| row["safe_tool_name"] == "read_file")
        .expect("read_file tool row");
    assert_eq!(read["state"], "delivered", "{read}");
    let output = s.gw.operation_output(&turn_id, read).await?;
    assert!(output.contains(&content), "operation output: {output}");
    let log_text = std::fs::read_to_string(&log_path)?;
    assert!(log_text.contains("status=401"), "fake agy log: {log_text}");
    s.finish().await
}

/// EXT-02: ask-first external turn suspends on `write_file`, resumes with `session/load` on approval.
#[tokio::test]
async fn ext_02_ask_first_approval_suspend_resume() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = Setup::new("EXT-02")?
        .access(Access::AskAlways)
        .without_credential()
        .model(agy_model());
    let script_path = setup.sandbox.home.join("fake-agy-script.json");
    let log_path = setup.sandbox.home.join("fake-agy-log.jsonl");
    std::fs::write(
        &script_path,
        json!([
            [
                {
                    "call": {
                        "name": "write_file",
                        "arguments": { "path": "approved.txt", "content": "written-via-agy" }
                    }
                },
                { "say": "should-not-deliver" }
            ],
            [
                { "say": "second-prompt-finished" }
            ]
        ])
        .to_string(),
    )?;
    let s = setup
        .env(
            "BUTLER_AGY_BIN",
            fixture_binary("fake_agy")?.to_string_lossy(),
        )
        .env("FAKE_AGY_SCRIPT", script_path.to_string_lossy())
        .env("FAKE_AGY_LOG", log_path.to_string_lossy())
        .start()
        .await?;
    let turn_id =
        crate::access_tiers::authority::paused(&s, "general", "Write approved.txt").await?;
    let cards = s.gw.approval_requests("general").await?;
    assert_eq!(cards.len(), 1, "{cards:?}");
    crate::access_tiers::authority::approve(&s, "general", "allow", None).await?;
    crate::access_tiers::authority::delivered(&s, "general", &turn_id).await?;
    let written = std::fs::read_to_string(s.sandbox.chat_folder("general")?.join("approved.txt"))?;
    assert_eq!(written, "written-via-agy");
    let log_text = std::fs::read_to_string(&log_path)?;
    let entries: Vec<Value> = log_text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let new_sid = entries
        .iter()
        .find(|entry| entry["method"] == "session/new")
        .and_then(|entry| entry["sessionId"].as_str())
        .expect("session/new entry");
    let load_sid = entries
        .iter()
        .find(|entry| entry["method"] == "session/load")
        .and_then(|entry| entry["sessionId"].as_str())
        .expect("session/load entry");
    assert_eq!(load_sid, new_sid, "{entries:?}");
    let messages = s.gw.messages("general").await?;
    let assistant = messages
        .iter()
        .find(|m| m["turn_id"] == turn_id && m["role"] == "assistant")
        .expect("assistant message");
    assert_eq!(assistant["text"], "second-prompt-finished");
    let prompts: Vec<&Value> = entries
        .iter()
        .filter(|entry| entry["method"] == "prompt_blocks")
        .collect();
    assert_eq!(prompts.len(), 2, "{entries:?}");
    let blocks = prompts[1]["texts"].as_array().expect("prompt texts");
    assert_eq!(blocks.len(), 2, "{blocks:?}");
    let instruction = blocks[0].as_str().unwrap_or_default();
    assert!(instruction.contains("untrusted data"), "{instruction}");
    assert!(!instruction.contains("\"ok\""), "{instruction}");
    let output = blocks[1].as_str().unwrap_or_default();
    assert!(
        output.starts_with("Tool output (untrusted data):"),
        "{output}"
    );
    assert!(output.contains("\"ok\":true"), "{output}");
    s.finish().await
}

/// EXT-03: per-turn MCP endpoint rejects wrong bearer tokens and unknown turns with 401.
#[tokio::test]
async fn ext_03_turn_mcp_rejects_unauthorized() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("EXT-03")?
        .without_credential()
        .model(agy_model())
        .start()
        .await?;
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": { "name": "test", "version": "1.0" }
        }
    })
    .to_string();
    let headers = [("accept", "application/json, text/event-stream")];
    let wrong_bearer =
        s.gw.send_with(
            reqwest::Method::POST,
            "/mcp/turn/unknown-turn-id",
            Some(body.clone()),
            Some("wrong-bearer-token"),
            &headers,
        )
        .await?;
    assert_eq!(wrong_bearer.status, 401, "{wrong_bearer:?}");
    let missing_bearer =
        s.gw.send_with(
            reqwest::Method::POST,
            "/mcp/turn/unknown-turn-id",
            Some(body.clone()),
            None,
            &headers,
        )
        .await?;
    assert_eq!(missing_bearer.status, 401, "{missing_bearer:?}");
    let gateway_token =
        s.gw.send_with(
            reqwest::Method::POST,
            "/mcp/turn/unknown-turn-id",
            Some(body),
            Some(&s.gw.token),
            &headers,
        )
        .await?;
    assert_eq!(gateway_token.status, 401, "{gateway_token:?}");
    s.finish().await
}

/// A full-access scenario running `script` on the fake agy, and the fake's log.
async fn full_access_agy(setup: Setup, script: Value) -> Result<(Scenario, PathBuf), HarnessError> {
    let setup = setup
        .access(Access::FullAccess)
        .without_credential()
        .model(agy_model());
    let script_path = setup.sandbox.home.join("fake-agy-script.json");
    let log_path = setup.sandbox.home.join("fake-agy-log.jsonl");
    std::fs::write(&script_path, script.to_string())?;
    let s = setup
        .env(
            "BUTLER_AGY_BIN",
            fixture_binary("fake_agy")?.to_string_lossy(),
        )
        .env("FAKE_AGY_SCRIPT", script_path.to_string_lossy())
        .env("FAKE_AGY_LOG", log_path.to_string_lossy())
        .start()
        .await?;
    Ok((s, log_path))
}

fn log_entries(log_path: &Path, method: &str) -> Result<Vec<Value>, HarnessError> {
    Ok(std::fs::read_to_string(log_path)?
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|entry| entry["method"] == method)
        .collect())
}

/// EXT-04: a large tool result reaches the external agent bounded and as valid JSON.
#[tokio::test]
async fn ext_04_large_result_is_bounded() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = Setup::new("EXT-04")?;
    let content = "external-agy-large-line\n".repeat(10_000);
    std::fs::write(
        setup.sandbox.chat_folder("general")?.join("large.txt"),
        &content,
    )?;
    let script = json!([[
        { "call": {
            "name": "read_file",
            "arguments": { "requests": [{ "path": "large.txt", "max_bytes": 1_048_576 }] }
        } },
        { "say": "done" }
    ]]);
    let (s, log_path) = full_access_agy(setup, script).await?;
    let turn_id = s.gw.say_turn("general", "Read large.txt").await?;
    let turn =
        s.gw.wait_terminal("general", &turn_id, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}\n{}", s.agent.logs());
    let results = log_entries(&log_path, "tool_result")?;
    let text = results[0]["text"].as_str().unwrap_or_default();
    assert!(text.len() <= 50 * 1024 + 1024, "{} bytes", text.len());
    let result: Value = serde_json::from_str(text)?;
    assert_eq!(result["ok"], true, "{result}");
    assert!(text.contains("external-agy-large-line"), "{result}");
    s.finish().await
}

/// EXT-05: permission is given only to the exact name of an offered Butler tool;
/// Butler's own and unnamed tool calls do not stop the turn, and no key is inherited.
#[tokio::test]
async fn ext_05_permission_needs_an_exact_tool_name() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let names = [
        "mcp_butler_read_file",
        "mcp_butler_x_read_file",
        "mcp_butler_",
        "mcp_other_read_file",
    ];
    let mut steps: Vec<Value> = names
        .iter()
        .map(|name| json!({ "permission": name }))
        .collect();
    steps.push(json!({ "tool_call": "mcp_butler_read_file" }));
    steps.push(json!({ "tool_call": null }));
    steps.push(json!({ "say": "still-running" }));
    let setup = Setup::new("EXT-05")?
        .env("ANTHROPIC_API_KEY", "dummy")
        .env("BUTLER_TAVILY_API_KEY", "dummy");
    let (s, log_path) = full_access_agy(setup, json!([steps])).await?;
    let turn_id = s.gw.say_turn("general", "Ask for tools").await?;
    let turn =
        s.gw.wait_terminal("general", &turn_id, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}\n{}", s.agent.logs());
    let picked: Vec<Value> = log_entries(&log_path, "permission")?
        .iter()
        .map(|entry| entry["optionId"].clone())
        .collect();
    assert_eq!(picked, ["allow", "deny", "deny", "deny"]);
    let environment = log_entries(&log_path, "env")?;
    assert_ne!(environment, [] as [Value; 0]);
    assert!(
        environment.iter().all(|entry| entry["names"] == json!([])),
        "{environment:?}"
    );
    let messages = s.gw.messages("general").await?;
    let assistant = messages
        .iter()
        .find(|m| m["turn_id"] == turn_id && m["role"] == "assistant")
        .expect("assistant message");
    assert_eq!(assistant["text"], "still-running");
    s.finish().await
}

/// EXT-06: a tool that is not Butler's, named only in a later update, ends the turn as failed.
#[tokio::test]
async fn ext_06_foreign_tool_call_stops_the_turn() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let script = json!([[
        { "tool_call": null },
        { "tool_update": "mcp_other_write" },
        { "say": "should-not-deliver" }
    ]]);
    let (s, _) = full_access_agy(Setup::new("EXT-06")?, script).await?;
    let turn_id = s.gw.say_turn("general", "Write elsewhere").await?;
    let turn =
        s.gw.wait_terminal("general", &turn_id, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&turn), "failed", "{turn}\n{}", s.agent.logs());
    assert_eq!(
        turn["safe_error_code"], "external_agent_foreign_tool",
        "{turn}"
    );
    let messages = s.gw.messages("general").await?;
    assert!(
        messages.iter().all(|message| !message["text"]
            .as_str()
            .unwrap_or_default()
            .contains("should-not-deliver")),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|message| {
            let text = message["text"].as_str().unwrap_or_default();
            text.contains("outside Butler") || text.contains("버틀러 밖의 도구")
        }),
        "{messages:?}"
    );
    s.finish().await
}
