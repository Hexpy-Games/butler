//! Fake Antigravity ACP binary (`agy acp`) for stub-tier E2E tests.
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test crate HTTP drivers"
)]

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;

use butler_e2e::e2e::fake_env::{last_work_id, sensitive_env_names, wait_for_file, with_work_id};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines, Stdin};

#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum Step {
    Stream {
        stream: StreamStep,
    },
    Call {
        call: Value,
    },
    /// Calls the model wrote into one reply.
    Reply {
        reply: Vec<Value>,
    },
    CallWithToken {
        call_with_token: String,
        name: String,
        arguments: Value,
    },
    Say {
        say: String,
    },
    List {
        list: bool,
    },
    Permission {
        permission: String,
    },
    ToolUpdate {
        tool_update: String,
    },
    /// The prompt ends in an error.
    Fail {
        fail: String,
    },
    /// The turn stops here until this file exists.
    Wait {
        wait_for: PathBuf,
    },
    ToolCall {
        tool_call: Option<String>,
    },
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct StreamStep {
    thinking: Vec<String>,
    text: Vec<String>,
    hold: Option<PathBuf>,
    calls: Vec<Value>,
    then: Option<StreamTail>,
    stop_reason: Option<String>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct StreamTail {
    text: Vec<String>,
    calls: Vec<Value>,
}

struct FakeAgy {
    script: Vec<Vec<Step>>,
    log_path: PathBuf,
    client: reqwest::Client,
    stdout: tokio::io::Stdout,
    lines: Lines<BufReader<Stdin>>,
    session_id: Option<String>,
    mcp_url: Option<String>,
    mcp_auth: Option<String>,
    work_id: String,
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
        lines: BufReader::new(tokio::io::stdin()).lines(),
        session_id: None,
        mcp_url: None,
        mcp_auth: None,
        work_id: String::new(),
    };
    let env = json!({ "method": "env", "names": sensitive_env_names() });
    server.append_line(&env.to_string())?;
    while let Some(line) = server.lines.next_line().await? {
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
                let texts: Vec<&str> = params["prompt"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|block| block["text"].as_str())
                    .collect();
                let blocks = json!({ "method": "prompt_blocks", "texts": texts });
                self.append_line(&blocks.to_string())?;
                if let Some(work_id) = last_work_id(&texts.join("\n")) {
                    self.work_id = work_id;
                }
                match self.run_prompt(&session_id, index).await? {
                    Ok(reason) => self.reply(id, json!({ "stopReason": reason })).await,
                    Err(message) => {
                        let error = json!({ "code": -32000, "message": message });
                        self.write_json(&json!({ "jsonrpc": "2.0", "id": id, "error": error }))
                            .await
                    }
                }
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

    /// Returns the prompt’s stop reason or RPC error.
    async fn run_prompt(
        &mut self,
        session_id: &str,
        index: usize,
    ) -> Result<Result<String, String>, AnyErr> {
        let steps = self.script.get(index).cloned().unwrap_or_default();
        let mut last_result = String::new();
        for step in steps {
            match step {
                Step::Stream { stream } => {
                    last_result = self.run_stream(session_id, &stream).await?;
                    if let Some(reason) = stream.stop_reason {
                        return Ok(Ok(reason));
                    }
                }
                Step::Call { call } => {
                    last_result = self.run_reply(session_id, &[call], true).await?;
                }
                Step::Reply { reply } => {
                    last_result = self.run_reply(session_id, &reply, true).await?;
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
                    self.notify_update(session_id, update).await?;
                }
                Step::List { list: true } => {
                    let logged = json!({ "method": "tools", "names": self.list_tools().await? });
                    self.append_line(&logged.to_string())?;
                }
                Step::List { list: false } => {}
                Step::Permission { permission } => {
                    self.ask_permission(session_id, &permission).await?;
                }
                Step::ToolUpdate { tool_update } => {
                    let update = json!({
                        "sessionUpdate": "tool_call_update",
                        "toolCallId": uuid::Uuid::new_v4().to_string(),
                        "name": tool_update
                    });
                    self.notify_update(session_id, update).await?;
                }
                Step::Fail { fail } => return Ok(Err(fail)),
                Step::Wait { wait_for } => wait_for_file(&wait_for).await,
                Step::ToolCall { tool_call } => {
                    let mut update = json!({
                        "sessionUpdate": "tool_call",
                        "toolCallId": uuid::Uuid::new_v4().to_string(),
                        "title": "Tool"
                    });
                    if let Some(name) = tool_call {
                        update["name"] = name.into();
                    }
                    self.notify_update(session_id, update).await?;
                }
            }
        }
        Ok(Ok("end_turn".to_owned()))
    }

    async fn run_stream(&mut self, session_id: &str, step: &StreamStep) -> Result<String, AnyErr> {
        for text in &step.thinking {
            self.notify_update(
                session_id,
                json!({
                    "sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":text}
                }),
            )
            .await?;
        }
        let parts = std::iter::once((&step.text, &step.calls, step.hold.as_ref()))
            .chain(step.then.iter().map(|tail| (&tail.text, &tail.calls, None)));
        let mut last_result = String::new();
        for (part, (chunks, calls, hold)) in parts.enumerate() {
            for (index, text) in chunks.iter().enumerate() {
                self.notify_update(
                    session_id,
                    json!({
                        "sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}
                    }),
                )
                .await?;
                if index == 0
                    && let Some(hold) = hold
                {
                    wait_for_file(hold).await;
                }
            }
            if part == 0 || !calls.is_empty() {
                last_result = self.run_reply(session_id, calls, part == 0).await?;
            }
        }
        Ok(last_result)
    }

    /// Runs calls and returns the last result.
    async fn run_reply(
        &mut self,
        session_id: &str,
        calls: &[Value],
        starts_reply: bool,
    ) -> Result<String, AnyErr> {
        if starts_reply {
            // agy reports the usage of a reply once, ahead of the reply's calls.
            let usage = json!({ "sessionUpdate": "usage_update", "used": 1, "size": 9 });
            self.notify_update(session_id, usage).await?;
        }
        let mut last_result = String::new();
        for call in calls {
            let name = call["name"].as_str().unwrap_or_default();
            let arguments = with_work_id(&call["arguments"], &self.work_id);
            let (_, response) = self.call_mcp(None, name, &arguments).await?;
            let text = response
                .pointer("/result/content/0/text")
                .and_then(Value::as_str);
            last_result = text.map_or_else(|| response.to_string(), str::to_owned);
            if let Some(work_id) = last_work_id(&last_result) {
                self.work_id = work_id;
            }
            let logged = json!({ "method": "tool_result", "text": last_result });
            self.append_line(&logged.to_string())?;
        }
        Ok(last_result)
    }

    async fn notify_update(&mut self, session_id: &str, update: Value) -> Result<(), AnyErr> {
        let params = json!({ "sessionId": session_id, "update": update });
        let note = json!({ "jsonrpc": "2.0", "method": "session/update", "params": params });
        self.write_json(&note).await
    }

    /// Asks Butler to permit `name` and logs the option it picked.
    async fn ask_permission(&mut self, session_id: &str, name: &str) -> Result<(), AnyErr> {
        let id = format!("permission-{}", uuid::Uuid::new_v4());
        let options = json!([
            { "optionId": "allow", "kind": "allow_once" },
            { "optionId": "deny", "kind": "reject_once" }
        ]);
        let params =
            json!({ "sessionId": session_id, "toolCall": { "name": name }, "options": options });
        let request = json!({
            "jsonrpc": "2.0", "id": id,
            "method": "session/request_permission", "params": params
        });
        self.write_json(&request).await?;
        while let Some(line) = self.lines.next_line().await? {
            let reply: Value = serde_json::from_str(line.trim()).unwrap_or(Value::Null);
            if reply["id"].as_str() != Some(&id) {
                continue;
            }
            let option = &reply["result"]["outcome"]["optionId"];
            let logged = json!({ "method": "permission", "name": name, "optionId": option });
            return self.append_line(&logged.to_string());
        }
        Err("stdin closed while waiting for the permission reply".into())
    }

    async fn list_tools(&self) -> Result<Value, AnyErr> {
        let url = self.mcp_url.as_deref().ok_or("missing mcp server url")?;
        let auth = self.mcp_auth.clone().unwrap_or_default();
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} });
        let (_, response) = self.mcp_post(url, &auth, &body).await?;
        let tools = response.pointer("/result/tools").and_then(Value::as_array);
        Ok(tools
            .into_iter()
            .flatten()
            .map(|tool| tool["name"].clone())
            .collect())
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
        // One write, so that processes running side by side keep whole lines.
        file.write_all(format!("{line}\n").as_bytes())?;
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
