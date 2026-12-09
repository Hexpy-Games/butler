//! Claude CLI (`claude -p --input-format stream-json --output-format stream-json`) external runner.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio_util::sync::CancellationToken;

use crate::btcc::{AgentLoopError, AgentLoopProgress, BtccCode, BtccError};

use super::super::ports::propagated;
use super::shared::{
    ExternalContext, ExternalLaunchConfig, ExternalToolHandler, LoopStep, PromptOutcome,
    SessionRefStore, StreamAccumulator, emit_event, io_err, next_child_event,
    sanitize_session_segment,
};

const RESULT_EXIT_GRACE: Duration = Duration::from_secs(5);

struct ClaudeSessionFiles {
    session_dir: PathBuf,
    instructions_path: PathBuf,
}

enum ClaudeTerminal {
    Answer(String),
    RuntimeFailure(String),
}

pub(super) struct ClaudeClient {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Lines<BufReader<ChildStdout>>,
    pending_builtins: HashMap<String, String>,
}

impl ClaudeClient {
    pub(super) async fn run<H: ExternalToolHandler>(
        launch: ExternalLaunchConfig,
        context: &mut ExternalContext<'_, H>,
    ) -> Result<Option<PromptOutcome>, AgentLoopError> {
        let files = write_instructions(
            &launch.data_root,
            &launch.session_id,
            launch.instructions.as_deref(),
        )
        .await
        .map_err(propagated)?;
        let Some(mut client) = Self::spawn(&launch, &files).await.map_err(propagated)? else {
            return Ok(None);
        };
        match client.drive(&launch.prompt, context).await {
            Ok(outcome) => Ok(Some(outcome)),
            Err(error) => {
                client
                    .fail_pending_builtins(context.progress, "Claude CLI stopped with an error.")
                    .await;
                client.kill().await;
                Err(error)
            }
        }
    }

    async fn spawn(
        launch: &ExternalLaunchConfig,
        files: &ClaudeSessionFiles,
    ) -> Result<Option<Self>, BtccError> {
        let binary = std::env::var("BUTLER_CLAUDE_BIN")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "claude".into());
        let stderr = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(files.session_dir.join("claude.log"))
            .await
            .map_err(|error| io_err("external_agent_log_open_failed", error))?
            .into_std()
            .await;
        let args = build_args(launch, &files.instructions_path);
        let mut child = match Command::new(&binary)
            .args(&args)
            .current_dir(&launch.workspace_dir)
            .env("BUTLER_TURN_TOKEN", &launch.token)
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
                "Claude CLI child stdio unavailable.",
            ));
        };
        Ok(Some(Self {
            child,
            stdin: Some(stdin),
            lines: BufReader::new(stdout).lines(),
            pending_builtins: HashMap::new(),
        }))
    }

    async fn drive<H: ExternalToolHandler>(
        &mut self,
        prompt: &str,
        context: &mut ExternalContext<'_, H>,
    ) -> Result<PromptOutcome, AgentLoopError> {
        let mut stream = StreamAccumulator::new();
        let line = json!({
            "type": "user",
            "message": { "role": "user", "content": prompt }
        });
        if let Err(error) = self.write_stdin_line(&line).await {
            stream.discard(context.progress).await;
            return Err(error);
        }
        loop {
            match next_child_event(&mut self.lines, context).await? {
                LoopStep::Cancelled => {
                    self.kill().await;
                    stream.discard(context.progress).await;
                    self.fail_pending_builtins(context.progress, "Cancelled")
                        .await;
                    return Err(propagated(super::super::invalid_contract(
                        BtccCode::TurnCancelled,
                    )));
                }
                LoopStep::Suspended(continuation) => {
                    self.kill().await;
                    stream.discard(context.progress).await;
                    self.fail_pending_builtins(context.progress, "Stopped: waiting for approval")
                        .await;
                    return Ok(PromptOutcome::Suspend(continuation));
                }
                LoopStep::Line(None) => {
                    stream.discard(context.progress).await;
                    self.fail_pending_builtins(
                        context.progress,
                        "Claude CLI closed stdout before returning a result.",
                    )
                    .await;
                    return Err(propagated(BtccError::relayed(
                        "external_agent_eof",
                        "Claude CLI closed stdout before returning a result.",
                    )));
                }
                LoopStep::Line(Some(raw)) => {
                    let Ok(parsed) = serde_json::from_str::<Value>(raw.trim()) else {
                        continue;
                    };
                    if let Some(terminal) = self
                        .handle_message(
                            &parsed,
                            &mut stream,
                            context.progress,
                            &mut context.session_refs,
                        )
                        .await?
                    {
                        return self
                            .finish_terminal(
                                terminal,
                                &stream,
                                context.progress,
                                context.cancellation,
                            )
                            .await;
                    }
                }
            }
        }
    }

    async fn finish_terminal(
        &mut self,
        terminal: ClaudeTerminal,
        stream: &StreamAccumulator,
        progress: &dyn AgentLoopProgress,
        cancellation: &CancellationToken,
    ) -> Result<PromptOutcome, AgentLoopError> {
        match terminal {
            ClaudeTerminal::Answer(answer) => {
                stream.complete(progress).await;
                self.wait_or_kill(cancellation, RESULT_EXIT_GRACE).await;
                Ok(PromptOutcome::Answer(answer))
            }
            ClaudeTerminal::RuntimeFailure(message) => {
                self.fail_pending_builtins(progress, &message).await;
                stream.discard(progress).await;
                self.wait_or_kill(cancellation, RESULT_EXIT_GRACE).await;
                Ok(PromptOutcome::RuntimeFailure(message))
            }
        }
    }

    async fn handle_message(
        &mut self,
        message: &Value,
        stream: &mut StreamAccumulator,
        progress: &dyn AgentLoopProgress,
        session_refs: &mut SessionRefStore<'_>,
    ) -> Result<Option<ClaudeTerminal>, AgentLoopError> {
        let Some(kind) = message.get("type").and_then(Value::as_str) else {
            return Ok(None);
        };
        match kind {
            "system" => {
                if message.get("subtype").and_then(Value::as_str) == Some("init")
                    && let Some(session_id) = non_empty_str(message.get("session_id"))
                {
                    session_refs.persist(&session_id).await?;
                }
                Ok(None)
            }
            "assistant" => {
                self.observe_assistant(message, stream, progress).await;
                Ok(None)
            }
            "user" => {
                self.observe_user(message, progress).await;
                Ok(None)
            }
            "result" => {
                if let Some(session_id) = non_empty_str(message.get("session_id")) {
                    session_refs.persist(&session_id).await?;
                }
                let text = message
                    .get("result")
                    .and_then(Value::as_str)
                    .map_or_else(|| stream.text.clone(), str::to_owned);
                let is_error = message
                    .get("is_error")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if is_error {
                    Ok(Some(ClaudeTerminal::RuntimeFailure(text)))
                } else {
                    Ok(Some(ClaudeTerminal::Answer(text)))
                }
            }
            _ => Ok(None),
        }
    }

    async fn observe_assistant(
        &mut self,
        message: &Value,
        stream: &mut StreamAccumulator,
        progress: &dyn AgentLoopProgress,
    ) {
        let Some(blocks) = content_blocks(message) else {
            return;
        };
        for block in blocks {
            match block.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(text) = block.get("text").and_then(Value::as_str) {
                        stream.push_delta(text, progress).await;
                    }
                }
                Some("tool_use") => {
                    let Some(name) = non_empty_str(block.get("name")) else {
                        continue;
                    };
                    if name.starts_with("mcp__butler__") {
                        continue;
                    }
                    let Some(id) = non_empty_str(block.get("id")) else {
                        continue;
                    };
                    self.pending_builtins.insert(id.clone(), name.clone());
                    emit_builtin_event(progress, "tool.started", "started", &id, &name, None).await;
                }
                _ => {}
            }
        }
    }

    async fn observe_user(&mut self, message: &Value, progress: &dyn AgentLoopProgress) {
        let Some(blocks) = content_blocks(message) else {
            return;
        };
        for block in blocks {
            if block.get("type").and_then(Value::as_str) != Some("tool_result") {
                continue;
            }
            let Some(id) = block.get("tool_use_id").and_then(Value::as_str) else {
                continue;
            };
            let Some(name) = self.pending_builtins.remove(id) else {
                continue;
            };
            let is_error = block
                .get("is_error")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if is_error {
                emit_builtin_event(progress, "tool.failed", "failed", id, &name, None).await;
            } else {
                emit_builtin_event(progress, "tool.completed", "completed", id, &name, None).await;
            }
        }
    }

    async fn fail_pending_builtins(&mut self, progress: &dyn AgentLoopProgress, reason: &str) {
        for (tool_use_id, tool_name) in self.pending_builtins.drain() {
            emit_builtin_event(
                progress,
                "tool.failed",
                "failed",
                &tool_use_id,
                &tool_name,
                Some(reason),
            )
            .await;
        }
    }

    async fn write_stdin_line(&mut self, value: &Value) -> Result<(), AgentLoopError> {
        let Some(stdin) = self.stdin.as_mut() else {
            return Err(propagated(BtccError::relayed(
                "external_agent_stdio_missing",
                "Claude CLI stdin closed.",
            )));
        };
        let mut bytes = serde_json::to_vec(value).map_err(|error| {
            propagated(BtccError::relay(
                "external_agent_json_error",
                "Claude stream JSON error.",
                error,
            ))
        })?;
        bytes.push(b'\n');
        stdin
            .write_all(&bytes)
            .await
            .map_err(|error| propagated(io_err("external_agent_write_failed", error)))?;
        stdin
            .flush()
            .await
            .map_err(|error| propagated(io_err("external_agent_write_failed", error)))
    }

    async fn wait_or_kill(&mut self, cancellation: &CancellationToken, grace: Duration) {
        drop(self.stdin.take());
        let exited = tokio::select! {
            biased;
            () = cancellation.cancelled() => false,
            result = tokio::time::timeout(grace, self.child.wait()) => result.is_ok(),
        };
        if !exited {
            self.kill().await;
        }
    }

    async fn kill(&mut self) {
        drop(self.stdin.take());
        let _ = self.child.start_kill();
        let _ = self.child.wait().await;
    }
}

fn build_args(launch: &ExternalLaunchConfig, instructions_path: &Path) -> Vec<String> {
    let base = launch.gateway_base_url.trim_end_matches('/');
    let mcp_config = json!({
        "mcpServers": {
            "butler": {
                "type": "http",
                "url": format!("{base}/mcp/turn/{}", launch.turn_id),
                "headers": {
                    "Authorization": "Bearer ${BUTLER_TURN_TOKEN}"
                }
            }
        }
    })
    .to_string();
    let settings = json!({
        "hooks": {
            "PreToolUse": [{
                "matcher": "*",
                "hooks": [{
                    "type": "http",
                    "url": format!("{base}/mcp/turn-hook/{}", launch.turn_id),
                    "timeout": 600,
                    "headers": {
                        "Authorization": "Bearer $BUTLER_TURN_TOKEN"
                    },
                    "allowedEnvVars": ["BUTLER_TURN_TOKEN"]
                }]
            }]
        }
    })
    .to_string();
    let model_id = launch
        .model
        .strip_prefix("claude-subscription/")
        .unwrap_or(&launch.model)
        .to_owned();
    let mut args = vec![
        "-p".into(),
        "--input-format".into(),
        "stream-json".into(),
        "--output-format".into(),
        "stream-json".into(),
        "--verbose".into(),
        "--append-system-prompt-file".into(),
        instructions_path.to_string_lossy().into_owned(),
        "--mcp-config".into(),
        mcp_config,
        "--strict-mcp-config".into(),
        "--permission-mode".into(),
        "default".into(),
        "--permission-prompt-tool".into(),
        "mcp__butler__permission".into(),
        "--settings".into(),
        settings,
        "--model".into(),
        model_id,
    ];
    if let Some(resume_id) = &launch.stored_session_id {
        args.push("--resume".into());
        args.push(resume_id.clone());
    }
    args
}

async fn write_instructions(
    data_root: &Path,
    session_id: &str,
    instructions: Option<&str>,
) -> Result<ClaudeSessionFiles, BtccError> {
    let folder = sanitize_session_segment(session_id);
    let session_dir = data_root.join("external").join("claude").join(folder);
    tokio::fs::create_dir_all(&session_dir)
        .await
        .map_err(|error| BtccError::relay("external_agent_dir_failed", error.to_string(), error))?;
    let instructions_path = session_dir.join("instructions.md");
    tokio::fs::write(&instructions_path, instructions.unwrap_or_default())
        .await
        .map_err(|error| {
            BtccError::relay(
                "external_agent_prompt_write_failed",
                error.to_string(),
                error,
            )
        })?;
    Ok(ClaudeSessionFiles {
        session_dir,
        instructions_path,
    })
}

fn content_blocks(message: &Value) -> Option<&[Value]> {
    message
        .pointer("/message/content")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
}

fn non_empty_str(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

async fn emit_builtin_event(
    progress: &dyn AgentLoopProgress,
    kind: &str,
    status: &str,
    tool_use_id: &str,
    tool_name: &str,
    reason: Option<&str>,
) {
    let mut payload = Map::from_iter([
        ("safeLabel".into(), Value::String(tool_name.to_owned())),
        ("toolName".into(), Value::String(tool_name.to_owned())),
        ("toolCallId".into(), Value::String(tool_use_id.to_owned())),
        ("activityKind".into(), Value::String("used_tool".into())),
        ("bridgePhase".into(), Value::String("btcc_operation".into())),
        (
            "semanticBlockId".into(),
            Value::String(format!("tool-{tool_use_id}")),
        ),
        ("operationStatus".into(), Value::String(status.to_owned())),
    ]);
    if let Some(reason) = reason {
        payload.insert("reason".into(), Value::String(reason.to_owned()));
    }
    emit_event(progress, kind, payload).await;
}
