//! ACP (Agent Client Protocol) stdio client for Antigravity (`agy acp`).

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::process::Stdio;

use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::btcc::{AgentLoopError, AgentLoopProgress, BtccCode, BtccError, RuntimeTurnEventInput};

use super::super::continuation::AuthorityLoopContinuation;
use super::super::ports::propagated;
use super::registry::ToolRequest;

pub(super) enum ToolDispatchOutcome {
    Continue,
    Suspend(Box<AuthorityLoopContinuation>),
}

pub(super) trait ExternalToolHandler: Send {
    fn handle<'a>(
        &'a mut self,
        request: ToolRequest,
    ) -> Pin<Box<dyn Future<Output = Result<ToolDispatchOutcome, AgentLoopError>> + Send + 'a>>;
}

pub(super) enum PromptOutcome {
    Answer(String),
    Suspend(Box<AuthorityLoopContinuation>),
}

pub(super) struct AcpSessionConfig {
    pub cwd: String,
    pub turn_id: String,
    pub token: String,
    pub gateway_base_url: String,
    pub model_id: String,
    pub stored_session_id: Option<String>,
}

pub(super) struct AcpContext<'a, H> {
    pub tool_rx: &'a mut mpsc::UnboundedReceiver<ToolRequest>,
    pub handler: &'a mut H,
    pub progress: &'a dyn AgentLoopProgress,
    pub cancellation: &'a CancellationToken,
}

pub(super) struct AcpClient {
    child: Child,
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    next_id: u64,
    session_id: Option<String>,
}

impl AcpClient {
    pub(super) async fn spawn(session_dir: &Path) -> Result<Option<Self>, BtccError> {
        let binary = std::env::var("BUTLER_AGY_BIN")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "agy".into());
        let stderr = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(session_dir.join("agy-stderr.log"))
            .await
            .map_err(|error| io_err("external_agent_log_open_failed", error))?
            .into_std()
            .await;
        let mut child = match Command::new(&binary)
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
        }))
    }

    pub(super) async fn kill(&mut self) {
        let _ = self.child.start_kill();
        let _ = self.child.wait().await;
    }

    pub(super) async fn cancel_and_kill(&mut self) {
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

    pub(super) async fn initialize<H: ExternalToolHandler>(
        &mut self,
        context: &mut AcpContext<'_, H>,
    ) -> Result<(), AgentLoopError> {
        let params = json!({
            "protocolVersion": 1,
            "clientCapabilities": {
                "fs": { "readTextFile": false, "writeTextFile": false },
                "terminal": false
            }
        });
        let response = self.request_control("initialize", params, context).await?;
        require_ok(&response, "initialize")?;
        Ok(())
    }

    pub(super) async fn open_session<H: ExternalToolHandler>(
        &mut self,
        config: &AcpSessionConfig,
        context: &mut AcpContext<'_, H>,
    ) -> Result<String, AgentLoopError> {
        let mcp_servers = mcp_servers_value(config);
        let meta = json!({ "antigravity": { "eagerMcpServers": ["butler"] } });
        if let Some(stored) = &config.stored_session_id {
            let params = json!({
                "sessionId": stored,
                "cwd": config.cwd,
                "mcpServers": mcp_servers,
                "_meta": meta
            });
            let response = self
                .request_control("session/load", params, context)
                .await?;
            if response.get("error").is_none() {
                let session_id = response
                    .get("result")
                    .and_then(|value| value["sessionId"].as_str())
                    .unwrap_or(stored)
                    .to_owned();
                self.session_id = Some(session_id.clone());
                return Ok(session_id);
            }
        }
        let params = json!({
            "cwd": config.cwd,
            "mcpServers": mcp_servers,
            "_meta": meta
        });
        let response = self.request_control("session/new", params, context).await?;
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
        Ok(session_id)
    }

    pub(super) async fn set_model<H: ExternalToolHandler>(
        &mut self,
        session_id: &str,
        model_id: &str,
        context: &mut AcpContext<'_, H>,
    ) -> Result<(), AgentLoopError> {
        let params = json!({
            "sessionId": session_id,
            "configId": "model",
            "value": model_id
        });
        let response = self
            .request_control("session/set_config_option", params, context)
            .await?;
        require_ok(&response, "session/set_config_option")?;
        Ok(())
    }

    pub(super) async fn prompt<H: ExternalToolHandler>(
        &mut self,
        session_id: &str,
        prompt_text: &str,
        context: &mut AcpContext<'_, H>,
    ) -> Result<PromptOutcome, AgentLoopError> {
        let mut stream = StreamAccumulator::new();
        let params = json!({
            "sessionId": session_id,
            "prompt": [{ "type": "text", "text": prompt_text }]
        });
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
        context: &mut AcpContext<'_, H>,
    ) -> Result<Value, AgentLoopError> {
        match self.request(method, params, None, context).await? {
            RpcOutcome::Response(response) => Ok(response),
            RpcOutcome::Suspended(_) => Err(rpc_err(format!(
                "Unexpected approval suspension during {method}."
            ))),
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
        context: &mut AcpContext<'_, H>,
    ) -> Result<RpcOutcome, AgentLoopError> {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.send_json(&message).await?;
        loop {
            tokio::select! {
                biased;
                () = context.cancellation.cancelled() => {
                    self.cancel_and_kill().await;
                    return Err(propagated(super::super::invalid_contract(BtccCode::TurnCancelled)));
                }
                request = context.tool_rx.recv() => {
                    if let Some(request) = request
                        && let ToolDispatchOutcome::Suspend(continuation) =
                            context.handler.handle(request).await?
                    {
                        self.cancel_and_kill().await;
                        return Ok(RpcOutcome::Suspended(continuation));
                    }
                }
                line = self.lines.next_line() => {
                    let line = line.map_err(|error| {
                        propagated(io_err("external_agent_read_failed", error))
                    })?;
                    let Some(line) = line else {
                        return Err(propagated(BtccError::relayed(
                            "external_agent_eof",
                            format!("Antigravity closed stdout while waiting for {method}."),
                        )));
                    };
                    let Ok(parsed) = serde_json::from_str::<Value>(line.trim()) else {
                        continue;
                    };
                    if let Some(response) = self
                        .handle_message(parsed, id, stream.as_deref_mut(), context.progress)
                        .await?
                    {
                        return Ok(RpcOutcome::Response(response));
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
    ) -> Result<Option<Value>, AgentLoopError> {
        if let Some(method) = message.get("method").and_then(Value::as_str) {
            if let Some(request_id) = message.get("id").cloned() {
                self.handle_agent_request(method, request_id, message.get("params"))
                    .await?;
            } else if method == "session/update"
                && let Some(stream) = stream
                && let Some(params) = message.get("params")
            {
                stream.observe_update(params, progress).await;
            }
            return Ok(None);
        }
        Ok((message.get("id").and_then(Value::as_u64) == Some(expected_id)).then_some(message))
    }

    async fn handle_agent_request(
        &mut self,
        method: &str,
        id: Value,
        params: Option<&Value>,
    ) -> Result<(), AgentLoopError> {
        if method == "session/request_permission" {
            let option_id = select_permission_option(params);
            let outcome = json!({ "outcome": "selected", "optionId": option_id });
            let response = json!({ "jsonrpc": "2.0", "id": id, "result": { "outcome": outcome } });
            return self.send_json(&response).await;
        }
        let error = json!({ "code": -32601, "message": "not supported" });
        self.send_json(&json!({ "jsonrpc": "2.0", "id": id, "error": error }))
            .await
    }
}

enum RpcOutcome {
    Response(Value),
    Suspended(Box<AuthorityLoopContinuation>),
}

struct StreamAccumulator {
    stream_id: String,
    sequence: u64,
    text: String,
}

impl StreamAccumulator {
    fn new() -> Self {
        Self {
            stream_id: format!("ext-stream-{}", uuid::Uuid::new_v4()),
            sequence: 0,
            text: String::new(),
        }
    }

    async fn observe_update(&mut self, params: &Value, progress: &dyn AgentLoopProgress) {
        let Some(update) = params.get("update") else {
            return;
        };
        if update["sessionUpdate"].as_str() != Some("agent_message_chunk") {
            return;
        }
        let Some(delta) = update
            .pointer("/content/text")
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
        else {
            return;
        };
        self.text.push_str(delta);
        self.sequence = self.sequence.saturating_add(1);
        let payload = Map::from_iter([
            ("streamId".into(), self.stream_id.clone().into()),
            ("sequence".into(), self.sequence.into()),
            ("textDelta".into(), delta.into()),
            ("target".into(), "final_candidate".into()),
        ]);
        emit_event(progress, "model.stream.text_delta", payload).await;
    }

    async fn complete(&self, progress: &dyn AgentLoopProgress) {
        let payload = Map::from_iter([
            ("streamId".into(), self.stream_id.clone().into()),
            ("status".into(), "completed".into()),
        ]);
        emit_event(progress, "model.stream.completed", payload).await;
    }

    async fn discard(&self, progress: &dyn AgentLoopProgress) {
        if self.sequence == 0 {
            return;
        }
        let payload = Map::from_iter([
            ("streamId".into(), self.stream_id.clone().into()),
            ("status".into(), "discarded".into()),
        ]);
        emit_event(progress, "model.stream.completed", payload).await;
    }
}

async fn emit_event(progress: &dyn AgentLoopProgress, kind: &str, payload: Map<String, Value>) {
    let mut event = RuntimeTurnEventInput::new(kind);
    event.payload = Some(payload);
    let _ = progress.emit(event).await;
}

fn io_err(code: &'static str, error: std::io::Error) -> BtccError {
    BtccError::relay(code, error.to_string(), error)
}

fn rpc_err(message: String) -> AgentLoopError {
    propagated(BtccError::relayed("external_agent_rpc_failed", message))
}

fn mcp_servers_value(config: &AcpSessionConfig) -> Value {
    let base = config.gateway_base_url.trim_end_matches('/');
    json!([{
        "type": "http",
        "name": "butler",
        "url": format!("{base}/mcp/turn/{}", config.turn_id),
        "headers": [{ "name": "Authorization", "value": format!("Bearer {}", config.token) }]
    }])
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

fn select_permission_option(params: Option<&Value>) -> String {
    let allow = params.is_some_and(is_butler_mcp_tool);
    let wanted_id = if allow { "allow" } else { "deny" };
    let wanted_kind = if allow { "allow_once" } else { "reject_once" };
    params
        .and_then(|value| value["options"].as_array())
        .and_then(|options| {
            options
                .iter()
                .find(|option| {
                    option["optionId"].as_str() == Some(wanted_id)
                        || option["kind"].as_str() == Some(wanted_kind)
                })
                .and_then(|option| option["optionId"].as_str())
        })
        .unwrap_or(wanted_id)
        .to_owned()
}

fn is_butler_mcp_tool(params: &Value) -> bool {
    params
        .get("toolCall")
        .and_then(|call| call["name"].as_str())
        .is_some_and(|name| name.starts_with("mcp_butler_"))
}
