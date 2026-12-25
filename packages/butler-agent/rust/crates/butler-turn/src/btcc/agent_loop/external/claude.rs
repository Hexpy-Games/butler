//! Claude CLI (`claude -p --input-format stream-json --output-format stream-json`) external runner.

use std::collections::HashMap;
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio_util::sync::CancellationToken;

use crate::btcc::{AgentLoopError, AgentLoopProgress, BtccCode, BtccError};

use super::super::ports::propagated;
use super::claude_launch::{ClaudeSessionFiles, build_args, write_instructions};
use super::cli_path::CliProgram;
use super::cli_status::{CLAUDE_MIN_VERSION, CommandRun, meets_min_version, run_probe_command};
use super::shared::{
    ExternalContext, ExternalLaunchConfig, ExternalToolHandler, LoopStep, PromptOutcome,
    SessionRefStore, StreamAccumulator, claude_may_run, io_err, next_child_event,
    printable_tool_name,
};

const RESULT_EXIT_GRACE: Duration = Duration::from_secs(5);

enum ClaudeTerminal {
    Answer(String),
    RuntimeFailure(String),
    ForeignTool(String),
}

pub(super) struct ClaudeClient {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Lines<BufReader<ChildStdout>>,
    /// Names of the Butler tools offered this turn.
    tool_names: Vec<String>,
    /// Calls of other tools still waiting for a result, by `tool_use` id.
    foreign_calls: HashMap<String, String>,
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
        let Some(program) = super::cli_path::cli_program("claude-subscription").await else {
            return Ok(None);
        };
        // Judged before the turn process exists: an older CLI ignores
        // `CLAUDE_CODE_DISABLE_FILE_MENTIONS` and reads an `@/path` of the prompt.
        let probe = tokio::select! {
            biased;
            () = context.cancellation.cancelled() => {
                return Err(propagated(super::super::invalid_contract(BtccCode::TurnCancelled)));
            }
            probe = run_probe_command(&program, &["--version"], Some(&launch.workspace_dir)) => probe,
        };
        if matches!(probe, CommandRun::SpawnFailed) {
            return Ok(None);
        }
        if !proves_min_version(&probe) {
            return Ok(Some(PromptOutcome::RuntimeFailure(version_required())));
        }
        let Some(mut client) = Self::spawn(&program, &launch, &files)
            .await
            .map_err(propagated)?
        else {
            return Ok(None);
        };
        let prompt = if launch.stored_session_id.is_some() {
            launch.resume_prompt.as_deref().unwrap_or(&launch.prompt)
        } else {
            &launch.prompt
        };
        match client
            .drive(prompt, launch.tool_output.as_deref(), context)
            .await
        {
            Ok(outcome) => Ok(Some(outcome)),
            Err(error) => {
                client.kill().await;
                Err(error)
            }
        }
    }

    async fn spawn(
        program: &CliProgram,
        launch: &ExternalLaunchConfig,
        files: &ClaudeSessionFiles,
    ) -> Result<Option<Self>, BtccError> {
        let stderr = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(files.session_dir.join("claude.log"))
            .await
            .map_err(|error| io_err("external_agent_log_open_failed", error))?
            .into_std()
            .await;
        let args = build_args(launch, &files.instructions_path);
        let mut child = match program
            .command()
            .args(&args)
            .current_dir(&launch.workspace_dir)
            .env("BUTLER_TURN_TOKEN", &launch.token)
            .env("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1")
            // Else claude reads an `@/path` in the prompt itself, past the hook.
            .env("CLAUDE_CODE_DISABLE_FILE_MENTIONS", "1")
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
            tool_names: launch.tool_names.clone(),
            foreign_calls: HashMap::new(),
        }))
    }

    async fn drive<H: ExternalToolHandler>(
        &mut self,
        prompt: &str,
        tool_output: Option<&str>,
        context: &mut ExternalContext<'_, H>,
    ) -> Result<PromptOutcome, AgentLoopError> {
        let mut stream = StreamAccumulator::new();
        let outcome = self
            .exchange(prompt, tool_output, &mut stream, context)
            .await;
        // A failed or stopped run leaves no answer behind.
        if outcome.is_err() {
            stream.discard(context.progress).await;
        }
        outcome
    }

    async fn exchange<H: ExternalToolHandler>(
        &mut self,
        prompt: &str,
        tool_output: Option<&str>,
        stream: &mut StreamAccumulator,
        context: &mut ExternalContext<'_, H>,
    ) -> Result<PromptOutcome, AgentLoopError> {
        let content = match tool_output {
            Some(output) => json!([
                { "type": "text", "text": prompt },
                { "type": "text", "text": output }
            ]),
            None => json!(prompt),
        };
        let line = json!({
            "type": "user",
            "message": { "role": "user", "content": content }
        });
        self.write_stdin_line(&line).await?;
        loop {
            match next_child_event(&mut self.lines, context).await? {
                LoopStep::Cancelled => {
                    self.kill().await;
                    return Err(propagated(super::super::invalid_contract(
                        BtccCode::TurnCancelled,
                    )));
                }
                LoopStep::Suspended(continuation) => {
                    self.kill().await;
                    stream.discard(context.progress).await;
                    return Ok(PromptOutcome::Suspend(continuation));
                }
                LoopStep::Line(None) => {
                    return self
                        .finish_terminal(
                            ClaudeTerminal::RuntimeFailure(
                                "Claude CLI closed stdout before returning a result.".to_owned(),
                            ),
                            stream,
                            context.progress,
                            context.cancellation,
                        )
                        .await;
                }
                LoopStep::Line(Some(raw)) => {
                    let Ok(parsed) = serde_json::from_str::<Value>(raw.trim()) else {
                        continue;
                    };
                    if let Some(terminal) = self
                        .handle_message(
                            &parsed,
                            stream,
                            context.progress,
                            &mut context.session_refs,
                        )
                        .await?
                    {
                        return self
                            .finish_terminal(
                                terminal,
                                stream,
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
                stream.discard(progress).await;
                self.wait_or_kill(cancellation, RESULT_EXIT_GRACE).await;
                Ok(PromptOutcome::RuntimeFailure(message))
            }
            ClaudeTerminal::ForeignTool(name) => {
                self.kill().await;
                stream.discard(progress).await;
                Ok(PromptOutcome::ForeignTool(name))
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
                if message.get("subtype").and_then(Value::as_str) != Some("init") {
                    return Ok(None);
                }
                // An older CLI ignores `onFailure`, so its hook would fail open.
                let version = message["claude_code_version"].as_str().unwrap_or_default();
                if !meets_min_version(version, CLAUDE_MIN_VERSION) {
                    self.kill().await;
                    return Ok(Some(ClaudeTerminal::RuntimeFailure(version_required())));
                }
                if let Some(session_id) = non_empty_str(message.get("session_id")) {
                    session_refs.persist(&session_id).await?;
                }
                Ok(None)
            }
            "assistant" => {
                self.observe_assistant(message, stream, progress).await;
                Ok(None)
            }
            "user" => Ok(self.observe_user(message).map(ClaudeTerminal::ForeignTool)),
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
                Some("tool_use") => self.observe_tool_use(block),
                _ => {}
            }
        }
    }

    fn observe_tool_use(&mut self, block: &Value) {
        let (Some(id), Some(name)) = (
            non_empty_str(block.get("id")),
            non_empty_str(block.get("name")),
        ) else {
            return;
        };
        if !claude_may_run(&name, &self.tool_names) {
            self.foreign_calls.insert(id, printable_tool_name(&name));
        }
    }

    /// The name of a tool Butler did not offer that nevertheless ran. An error
    /// result means the hook or the CLI refused the call.
    fn observe_user(&mut self, message: &Value) -> Option<String> {
        content_blocks(message)?
            .iter()
            .filter(|block| block["type"] == "tool_result")
            .find_map(|block| {
                let name = self.foreign_calls.remove(block["tool_use_id"].as_str()?)?;
                (block["is_error"].as_bool() != Some(true)).then_some(name)
            })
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

/// Whether a `--version` run shows a CLI new enough. A failed or timed-out run
/// shows nothing.
fn proves_min_version(probe: &CommandRun) -> bool {
    matches!(probe, CommandRun::Exited { success: true, stdout }
        if String::from_utf8_lossy(stdout)
            .split_whitespace()
            .next()
            .is_some_and(|version| meets_min_version(version, CLAUDE_MIN_VERSION)))
}

fn version_required() -> String {
    format!("Claude CLI must be {CLAUDE_MIN_VERSION} or newer.")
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
