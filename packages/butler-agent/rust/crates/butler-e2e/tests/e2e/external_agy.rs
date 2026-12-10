//! EXT-01, EXT-02, EXT-03: external Antigravity (`agy acp`) agent loop and per-turn MCP endpoint.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "E2E assertions")]

use butler_e2e::e2e::{
    HarnessError,
    binary::fixture_binary,
    config::ModelChoice,
    gateway::{tool_rows, turn_state},
    nonce,
    scenario::{Access, Setup},
};
use serde_json::{Value, json};
use std::time::Duration;

fn agy_model() -> ModelChoice {
    ModelChoice {
        model: "agy/gemini-4-neon-high".into(),
        effort: Some("none".into()),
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
