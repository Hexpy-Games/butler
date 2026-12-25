//! ACP (Agent Client Protocol) stdio client for Antigravity (`agy acp`).

use std::path::Path;
use std::process::Stdio;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout};

use crate::btcc::{AgentLoopError, AgentLoopProgress, BtccCode, BtccError, ReasoningEffort};

use super::super::continuation::AuthorityLoopContinuation;
use super::super::ports::propagated;
use super::acp_launch::{
    AcpSessionConfig, ToolReport, mcp_servers_value, permission_outcome, tool_report,
    write_agent_definition,
};
use super::shared::{
    ExternalContext, ExternalLaunchConfig, ExternalToolHandler, LoopStep, PromptOutcome,
    StreamAccumulator, io_err, next_child_event,
};

pub(super) struct AcpClient {
    child: Child,
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    next_id: u64,
    session_id: Option<String>,
    tool_names: Vec<String>,
    unnamed_tool_reported: bool,
}

impl AcpClient {
    pub(super) async fn run<H: ExternalToolHandler>(
        launch: ExternalLaunchConfig,
        context: &mut ExternalContext<'_, H>,
    ) -> Result<Option<PromptOutcome>, AgentLoopError> {
        let session_dir = write_agent_definition(
            &launch.data_root,
            &launch.session_id,
            launch.instructions.as_deref(),
        )
        .await
        .map_err(propagated)?;
        let Some(mut client) = Self::spawn(&session_dir).await.map_err(propagated)? else {
            return Ok(None);
        };
        client.tool_names = launch.tool_names;
        let mut model_id = launch
            .model
            .strip_prefix("agy/")
            .unwrap_or(&launch.model)
            .to_owned();
        if launch.reasoning_effort != ReasoningEffort::None {
            model_id.push('-');
            model_id.push_str(launch.reasoning_effort.as_str());
        }
        let config = AcpSessionConfig {
            cwd: session_dir.to_string_lossy().into_owned(),
            turn_id: launch.turn_id,
            token: launch.token,
            gateway_base_url: launch.gateway_base_url,
            model_id,
            stored_session_id: launch.stored_session_id,
        };
        let result = client
            .drive(
                &config,
                &launch.prompt,
                launch.resume_prompt.as_deref(),
                launch.tool_output.as_deref(),
                context,
            )
            .await;
        client.kill().await;
        result.map(Some)
    }

    async fn drive<H: ExternalToolHandler>(
        &mut self,
        config: &AcpSessionConfig,
        prompt: &str,
        resume_prompt: Option<&str>,
        tool_output: Option<&str>,
        context: &mut ExternalContext<'_, H>,
    ) -> Result<PromptOutcome, AgentLoopError> {
        if let ControlOutcome::Eof(message) = self.initialize(context).await? {
            return Ok(PromptOutcome::RuntimeFailure(message));
        }
        let (agy_session_id, loaded) = match self.open_session(config, context).await? {
            ControlOutcome::Value(session) => session,
            ControlOutcome::Eof(message) => return Ok(PromptOutcome::RuntimeFailure(message)),
        };
        context.session_refs.persist(&agy_session_id).await?;
        if let ControlOutcome::Eof(message) = self
            .set_model(&agy_session_id, &config.model_id, context)
            .await?
        {
            return Ok(PromptOutcome::RuntimeFailure(message));
        }
        let prompt = if loaded {
            resume_prompt.unwrap_or(prompt)
        } else {
            prompt
        };
        self.prompt(&agy_session_id, prompt, tool_output, context)
            .await
    }

    async fn spawn(session_dir: &Path) -> Result<Option<Self>, BtccError> {
        let Some(program) = super::cli_path::cli_program("agy").await else {
            return Ok(None);
        };
        let stderr = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(session_dir.join("agy-stderr.log"))
            .await
            .map_err(|error| io_err("external_agent_log_open_failed", error))?
            .into_std()
            .await;
        let mut child = match program
            .command()
            .args(["acp", "--agent", "butler"])
            .current_dir(session_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::from(stderr))
            .kill_on_drop(true)
            .spawn()
        {
            Ok(child) => child,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(io_err("external_agent_spawn_failed", error)),
        };
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(BtccError::relayed(
                "external_agent_stdio_missing",
                "Antigravity child stdio unavailable.",
            ));
        };
        Ok(Some(Self {
            child,
            stdin,
            lines: BufReader::new(stdout).lines(),
            next_id: 1,
            session_id: None,
            tool_names: Vec::new(),
            unnamed_tool_reported: false,
        }))
    }

    async fn kill(&mut self) {
        let _ = self.child.start_kill();
        let _ = self.child.wait().await;
    }

    async fn cancel_and_kill(&mut self) {
        if let Some(session_id) = self.session_id.clone() {
            let note = json!({
                "jsonrpc": "2.0",
                "method": "session/cancel",
                "params": { "sessionId": session_id }
            });
            let _ = self.send_json(&note).await;
        }
        self.kill().await;
    }

    async fn initialize<H: ExternalToolHandler>(
        &mut self,
        context: &mut ExternalContext<'_, H>,
    ) -> Result<ControlOutcome<()>, AgentLoopError> {
        let params = json!({
            "protocolVersion": 1,
            "clientCapabilities": {
                "fs": { "readTextFile": false, "writeTextFile": false },
                "terminal": false
            }
        });
        let response = match self.request_control("initialize", params, context).await? {
            ControlOutcome::Value(response) => response,
            ControlOutcome::Eof(message) => return Ok(ControlOutcome::Eof(message)),
        };
        require_ok(&response, "initialize")?;
        Ok(ControlOutcome::Value(()))
    }

    async fn open_session<H: ExternalToolHandler>(
        &mut self,
        config: &AcpSessionConfig,
        context: &mut ExternalContext<'_, H>,
    ) -> Result<ControlOutcome<(String, bool)>, AgentLoopError> {
        let mcp_servers = mcp_servers_value(config);
        let meta = json!({ "antigravity": { "eagerMcpServers": ["butler"] } });
        if let Some(stored) = &config.stored_session_id {
            let params = json!({
                "sessionId": stored,
                "cwd": config.cwd,
                "mcpServers": mcp_servers,
                "_meta": meta
            });
            let response = match self
                .request_control("session/load", params, context)
                .await?
            {
                ControlOutcome::Value(response) => response,
                ControlOutcome::Eof(message) => return Ok(ControlOutcome::Eof(message)),
            };
            if response.get("error").is_none() {
                let session_id = response
                    .get("result")
                    .and_then(|value| value["sessionId"].as_str())
                    .unwrap_or(stored)
                    .to_owned();
                self.session_id = Some(session_id.clone());
                return Ok(ControlOutcome::Value((session_id, true)));
            }
        }
        let params = json!({
            "cwd": config.cwd,
            "mcpServers": mcp_servers,
            "_meta": meta
        });
        let response = match self.request_control("session/new", params, context).await? {
            ControlOutcome::Value(response) => response,
            ControlOutcome::Eof(message) => return Ok(ControlOutcome::Eof(message)),
        };
        let result = require_ok(&response, "session/new")?;
        let session_id = result["sessionId"]
            .as_str()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                propagated(BtccError::relayed(
                    "external_agent_session_missing",
                    "Antigravity session/new returned no sessionId.",
                ))
            })?
            .to_owned();
        self.session_id = Some(session_id.clone());
        Ok(ControlOutcome::Value((session_id, false)))
    }

    async fn set_model<H: ExternalToolHandler>(
        &mut self,
        session_id: &str,
        model_id: &str,
        context: &mut ExternalContext<'_, H>,
    ) -> Result<ControlOutcome<()>, AgentLoopError> {
        let params = json!({
            "sessionId": session_id,
            "configId": "model",
            "value": model_id
        });
        let response = match self
            .request_control("session/set_config_option", params, context)
            .await?
        {
            ControlOutcome::Value(response) => response,
            ControlOutcome::Eof(message) => return Ok(ControlOutcome::Eof(message)),
        };
        require_ok(&response, "session/set_config_option")?;
        Ok(ControlOutcome::Value(()))
    }

    async fn prompt<H: ExternalToolHandler>(
        &mut self,
        session_id: &str,
        prompt_text: &str,
        tool_output: Option<&str>,
        context: &mut ExternalContext<'_, H>,
    ) -> Result<PromptOutcome, AgentLoopError> {
        let mut stream = StreamAccumulator::new();
        let blocks: Vec<Value> = std::iter::once(prompt_text)
            .chain(tool_output)
            .map(|text| json!({ "type": "text", "text": text }))
            .collect();
        let params = json!({ "sessionId": session_id, "prompt": blocks });
        match self
            .request("session/prompt", params, Some(&mut stream), context)
            .await
        {
            Ok(RpcOutcome::Response(response)) => match require_ok(&response, "session/prompt") {
                Ok(_) => {
                    stream.complete(context.progress).await;
                    Ok(PromptOutcome::Answer(stream.text))
                }
                Err(error) => {
                    stream.discard(context.progress).await;
                    Err(error)
                }
            },
            Ok(RpcOutcome::Suspended(continuation)) => {
                stream.discard(context.progress).await;
                Ok(PromptOutcome::Suspend(continuation))
            }
            Ok(RpcOutcome::ForeignTool(name)) => {
                stream.discard(context.progress).await;
                Ok(PromptOutcome::ForeignTool(name))
            }
            Ok(RpcOutcome::Eof(message)) => {
                stream.discard(context.progress).await;
                Ok(PromptOutcome::RuntimeFailure(message))
            }
            Err(error) => {
                stream.discard(context.progress).await;
                Err(error)
            }
        }
    }

    async fn request_control<H: ExternalToolHandler>(
        &mut self,
        method: &str,
        params: Value,
        context: &mut ExternalContext<'_, H>,
    ) -> Result<ControlOutcome<Value>, AgentLoopError> {
        match self.request(method, params, None, context).await? {
            RpcOutcome::Response(response) => Ok(ControlOutcome::Value(response)),
            RpcOutcome::Eof(message) => Ok(ControlOutcome::Eof(message)),
            RpcOutcome::Suspended(_) => Err(rpc_err(format!(
                "Unexpected approval suspension during {method}."
            ))),
            RpcOutcome::ForeignTool(_) => {
                Err(rpc_err(format!("Unexpected tool call during {method}.")))
            }
        }
    }

    async fn send_json(&mut self, value: &Value) -> Result<(), AgentLoopError> {
        let mut bytes = serde_json::to_vec(value).map_err(|error| {
            propagated(BtccError::relay(
                "external_agent_json_error",
                "ACP JSON error.",
                error,
            ))
        })?;
        bytes.push(b'\n');
        self.stdin
            .write_all(&bytes)
            .await
            .map_err(|error| propagated(io_err("external_agent_write_failed", error)))?;
        self.stdin
            .flush()
            .await
            .map_err(|error| propagated(io_err("external_agent_write_failed", error)))
    }

    async fn request<H: ExternalToolHandler>(
        &mut self,
        method: &str,
        params: Value,
        mut stream: Option<&mut StreamAccumulator>,
        context: &mut ExternalContext<'_, H>,
    ) -> Result<RpcOutcome, AgentLoopError> {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.send_json(&message).await?;
        loop {
            match next_child_event(&mut self.lines, context).await? {
                LoopStep::Cancelled => {
                    self.cancel_and_kill().await;
                    return Err(propagated(super::super::invalid_contract(
                        BtccCode::TurnCancelled,
                    )));
                }
                LoopStep::Suspended(continuation) => {
                    self.cancel_and_kill().await;
                    return Ok(RpcOutcome::Suspended(continuation));
                }
                LoopStep::Line(None) => {
                    return Ok(RpcOutcome::Eof(format!(
                        "Antigravity closed stdout while waiting for {method}."
                    )));
                }
                LoopStep::Line(Some(line)) => {
                    let Ok(parsed) = serde_json::from_str::<Value>(line.trim()) else {
                        continue;
                    };
                    if let Some(outcome) = self
                        .handle_message(parsed, id, stream.as_deref_mut(), context.progress)
                        .await?
                    {
                        if matches!(outcome, RpcOutcome::ForeignTool(_)) {
                            self.cancel_and_kill().await;
                        }
                        return Ok(outcome);
                    }
                }
            }
        }
    }

    async fn handle_message(
        &mut self,
        message: Value,
        expected_id: u64,
        stream: Option<&mut StreamAccumulator>,
        progress: &dyn AgentLoopProgress,
    ) -> Result<Option<RpcOutcome>, AgentLoopError> {
        if let Some(method) = message.get("method").and_then(Value::as_str) {
            if let Some(request_id) = message.get("id").cloned() {
                self.handle_agent_request(method, request_id, message.get("params"))
                    .await?;
            } else if method == "session/update"
                && let Some(stream) = stream
                && let Some(params) = message.get("params")
            {
                if let Some(name) = self.foreign_tool(params) {
                    return Ok(Some(RpcOutcome::ForeignTool(name)));
                }
                observe_acp_update(stream, params, progress).await;
            }
            return Ok(None);
        }
        Ok(
            (message.get("id").and_then(Value::as_u64) == Some(expected_id))
                .then_some(RpcOutcome::Response(message)),
        )
    }

    /// The name of a reported tool call that is not one of Butler's.
    fn foreign_tool(&mut self, params: &Value) -> Option<String> {
        match tool_report(params, &self.tool_names) {
            ToolReport::Foreign(name) => return Some(name),
            ToolReport::Unnamed if !self.unnamed_tool_reported => {
                self.unnamed_tool_reported = true;
                butler_core::diagnostic!(
                    "warning: an unnamed tool call from the external agent could not be checked"
                );
            }
            ToolReport::Unnamed | ToolReport::Nothing => {}
        }
        None
    }

    async fn handle_agent_request(
        &mut self,
        method: &str,
        id: Value,
        params: Option<&Value>,
    ) -> Result<(), AgentLoopError> {
        if method == "session/request_permission" {
            let outcome = permission_outcome(params, &self.tool_names);
            let response = json!({ "jsonrpc": "2.0", "id": id, "result": { "outcome": outcome } });
            return self.send_json(&response).await;
        }
        let error = json!({ "code": -32601, "message": "not supported" });
        self.send_json(&json!({ "jsonrpc": "2.0", "id": id, "error": error }))
            .await
    }
}

enum ControlOutcome<T> {
    Value(T),
    Eof(String),
}

enum RpcOutcome {
    Response(Value),
    Suspended(Box<AuthorityLoopContinuation>),
    ForeignTool(String),
    Eof(String),
}

async fn observe_acp_update(
    stream: &mut StreamAccumulator,
    params: &Value,
    progress: &dyn AgentLoopProgress,
) {
    let Some(update) = params.get("update") else {
        return;
    };
    if update["sessionUpdate"].as_str() != Some("agent_message_chunk") {
        return;
    }
    if let Some(delta) = update.pointer("/content/text").and_then(Value::as_str) {
        stream.push_delta(delta, progress).await;
    }
}

fn rpc_err(message: String) -> AgentLoopError {
    propagated(BtccError::relayed("external_agent_rpc_failed", message))
}

fn require_ok<'a>(response: &'a Value, method: &str) -> Result<&'a Value, AgentLoopError> {
    if let Some(error) = response.get("error") {
        let detail = error["message"].as_str().unwrap_or("ACP error");
        return Err(rpc_err(format!("Antigravity {method} failed: {detail}")));
    }
    response
        .get("result")
        .ok_or_else(|| rpc_err(format!("Antigravity {method} returned no result.")))
}
