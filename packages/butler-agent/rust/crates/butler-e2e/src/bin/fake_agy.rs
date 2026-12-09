//! Fake Antigravity ACP binary (`agy acp`) for stub-tier E2E tests.
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test crate HTTP drivers"
)]

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum Step {
    Call {
        call: Value,
    },
    CallWithToken {
        call_with_token: String,
        name: String,
        arguments: Value,
    },
    Say {
        say: String,
    },
}

struct FakeAgy {
    script: Vec<Vec<Step>>,
    log_path: PathBuf,
    client: reqwest::Client,
    stdout: tokio::io::Stdout,
    session_id: Option<String>,
    mcp_url: Option<String>,
    mcp_auth: Option<String>,
}

type AnyErr = Box<dyn std::error::Error>;

#[tokio::main]
async fn main() -> Result<(), AnyErr> {
    let script_path = PathBuf::from(std::env::var("FAKE_AGY_SCRIPT")?);
    let log_path = PathBuf::from(std::env::var("FAKE_AGY_LOG")?);
    let script: Vec<Vec<Step>> = serde_json::from_str(&std::fs::read_to_string(&script_path)?)?;
    let mut server = FakeAgy {
        script,
        log_path,
        client: reqwest::Client::new(),
        stdout: tokio::io::stdout(),
        session_id: None,
        mcp_url: None,
        mcp_auth: None,
    };
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Some(line) = lines.next_line().await? {
        let Ok(message) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let Some(method) = message["method"].as_str() else {
            continue;
        };
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let id = message.get("id").cloned();
        server.dispatch(method, id, &params).await?;
    }
    Ok(())
}

impl FakeAgy {
    async fn dispatch(
        &mut self,
        method: &str,
        id: Option<Value>,
        params: &Value,
    ) -> Result<(), AnyErr> {
        match method {
            "initialize" => {
                self.append_log(method, None)?;
                let caps = json!({ "loadSession": true, "mcpCapabilities": { "http": true } });
                let result = json!({ "protocolVersion": 1, "agentCapabilities": caps });
                self.reply(id, result).await
            }
            "session/new" | "session/load" => {
                let session_id = if method == "session/new" {
                    format!("fake-agy-{}", uuid::Uuid::new_v4())
                } else {
                    params["sessionId"].as_str().unwrap_or_default().to_owned()
                };
                self.extract_mcp(params);
                self.session_id = Some(session_id.clone());
                self.append_log(method, Some(&session_id))?;
                self.reply(id, json!({ "sessionId": session_id })).await
            }
            "session/set_config_option" | "session/set_model" => {
                self.append_log(method, params["sessionId"].as_str())?;
                self.reply(id, json!({})).await
            }
            "session/cancel" => self.append_log(method, params["sessionId"].as_str()),
            "session/prompt" => {
                let session_id = params["sessionId"]
                    .as_str()
                    .or(self.session_id.as_deref())
                    .unwrap_or("")
                    .to_owned();
                let index = self.count_logged_prompts();
                self.append_log(method, Some(&session_id))?;
                self.run_prompt(&session_id, index).await?;
                self.reply(id, json!({ "stopReason": "end_turn" })).await
            }
            _ => {
                self.append_log(method, params["sessionId"].as_str())?;
                if let Some(id) = id {
                    let error = json!({ "code": -32601, "message": "not supported" });
                    let msg = json!({ "jsonrpc": "2.0", "id": id, "error": error });
                    self.write_json(&msg).await?;
                }
                Ok(())
            }
        }
    }

    async fn run_prompt(&mut self, session_id: &str, index: usize) -> Result<(), AnyErr> {
        let steps = self.script.get(index).cloned().unwrap_or_default();
        let mut last_result = String::new();
        for step in steps {
            match step {
                Step::Call { call } => {
                    let name = call["name"].as_str().unwrap_or_default();
                    let (_, response) = self.call_mcp(None, name, &call["arguments"]).await?;
                    let text = response
                        .pointer("/result/content/0/text")
                        .and_then(Value::as_str);
                    last_result = text.map_or_else(|| response.to_string(), str::to_owned);
                }
                Step::CallWithToken {
                    call_with_token,
                    name,
                    arguments,
                } => {
                    let token = Some(call_with_token.as_str());
                    let (status, _) = self.call_mcp(token, &name, &arguments).await?;
                    self.append_line(&format!("status={status}"))?;
                }
                Step::Say { say } => {
                    let text = say.replace("$LAST_RESULT", &last_result);
                    let content = json!({ "type": "text", "text": text });
                    let update =
                        json!({ "sessionUpdate": "agent_message_chunk", "content": content });
                    let params = json!({ "sessionId": session_id, "update": update });
                    let note =
                        json!({ "jsonrpc": "2.0", "method": "session/update", "params": params });
                    self.write_json(&note).await?;
                }
            }
        }
        Ok(())
    }

    async fn call_mcp(
        &self,
        token_override: Option<&str>,
        name: &str,
        arguments: &Value,
    ) -> Result<(u16, Value), AnyErr> {
        let url = self.mcp_url.as_deref().ok_or("missing mcp server url")?;
        let auth = token_override.map_or_else(
            || self.mcp_auth.clone().unwrap_or_default(),
            |token| format!("Bearer {token}"),
        );
        if token_override.is_none() {
            let info = json!({ "name": "fake-agy", "version": "1.0" });
            let params =
                json!({ "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": info });
            let init =
                json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": params });
            let _ = self.mcp_post(url, &auth, &init).await?;
        }
        let params = json!({ "name": name, "arguments": arguments });
        let body = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": params });
        self.mcp_post(url, &auth, &body).await
    }

    async fn mcp_post(&self, url: &str, auth: &str, body: &Value) -> Result<(u16, Value), AnyErr> {
        let mut request = self
            .client
            .post(url)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .body(body.to_string());
        if !auth.is_empty() {
            request = request.header("authorization", auth);
        }
        let response = request.send().await?;
        let status = response.status().as_u16();
        let text = response.text().await?;
        let parsed = serde_json::from_str(&text).unwrap_or(Value::String(text));
        Ok((status, parsed))
    }

    fn extract_mcp(&mut self, params: &Value) {
        let butler = params["mcpServers"].as_array().and_then(|servers| {
            servers
                .iter()
                .find(|server| server["name"].as_str() == Some("butler"))
                .or_else(|| servers.first())
        });
        let Some(butler) = butler else { return };
        self.mcp_url = butler["url"].as_str().map(str::to_owned);
        self.mcp_auth = butler["headers"].as_array().and_then(|headers| {
            headers.iter().find_map(|header| {
                header["name"]
                    .as_str()?
                    .eq_ignore_ascii_case("authorization")
                    .then(|| header["value"].as_str().map(str::to_owned))?
            })
        });
    }

    fn append_log(&self, method: &str, session_id: Option<&str>) -> Result<(), AnyErr> {
        let entry = json!({ "method": method, "sessionId": session_id });
        self.append_line(&entry.to_string())
    }

    fn append_line(&self, line: &str) -> Result<(), AnyErr> {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log_path)?;
        writeln!(file, "{line}")?;
        Ok(())
    }

    fn count_logged_prompts(&self) -> usize {
        std::fs::read_to_string(&self.log_path).map_or(0, |text| {
            text.lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .filter(|entry| entry["method"].as_str() == Some("session/prompt"))
                .count()
        })
    }

    async fn reply(&mut self, id: Option<Value>, result: Value) -> Result<(), AnyErr> {
        if let Some(id) = id {
            let message = json!({ "jsonrpc": "2.0", "id": id, "result": result });
            self.write_json(&message).await?;
        }
        Ok(())
    }

    async fn write_json(&mut self, value: &Value) -> Result<(), AnyErr> {
        let line = format!("{}\n", serde_json::to_string(value)?);
        self.stdout.write_all(line.as_bytes()).await?;
        self.stdout.flush().await?;
        Ok(())
    }
}
