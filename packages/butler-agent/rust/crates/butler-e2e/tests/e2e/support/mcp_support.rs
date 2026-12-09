//! Configure and probe the MCP fixture server.
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "E2E helpers shared by several test binaries; test assertions"
)]

use butler_e2e::e2e::{HarnessError, scenario::Scenario};
use serde_json::{Value, json};

pub(crate) const PROMPT: &str =
    "Call the e2e_echo tool of the MCP server named e2e and tell me the token it returns.";

pub(crate) async fn add_server(s: &Scenario, env: Vec<Value>) -> Result<Value, HarnessError> {
    let reply = s
        .gw
        .post(
            "/mcp-servers",
            json!({"id": "e2e", "display_name": "E2E fixture", "enabled": true, "transport": "stdio",
                   "command": butler_e2e::e2e::binary::mcp_fixture_binary()?, "args": [], "env": env}),
        )
        .await?;
    assert!(reply.status < 300, "add server: {}", reply.text);
    Ok(reply.data().clone())
}

pub(crate) async fn probe(s: &Scenario) -> Result<Value, HarnessError> {
    let reply = s.gw.post("/mcp-servers/e2e/probe", json!({})).await?;
    Ok(reply.body)
}

pub(crate) fn healthy(probe: &Value) -> bool {
    probe["data"]["servers"]
        .as_array()
        .and_then(|servers| servers.iter().find(|server| server["id"] == "e2e"))
        .is_some_and(|server| server["ok"] == true)
}
