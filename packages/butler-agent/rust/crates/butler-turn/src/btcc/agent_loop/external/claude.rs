//! Claude CLI (`claude -p --input-format stream-json --output-format stream-json`) external runner.

use std::collections::HashMap;
use std::io;
use std::process::Stdio;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio_util::sync::CancellationToken;

use crate::btcc::{AgentLoopError, AgentLoopProgress, BtccError};

use super::super::ports::propagated;
use super::claude_exit::ClaudeExits;
use super::claude_launch::{
    CONTINUED_NOTE, ClaudeSessionFiles, TURN_ENV, build_args, proves_min_version, turn_cancelled,
    version_required, write_instructions,
};
use super::cli_path::CliProgram;
use super::cli_status::{CLAUDE_MIN_VERSION, meets_min_version};
use super::shared::{
    AnswerCheck, ExternalContext, ExternalLaunchConfig, ExternalToolHandler, LoopStep,
    PromptOutcome, SessionRefStore, StreamAccumulator, check_unless_stopped, claude_may_run,
    io_err, next_child_event, printable_tool_name, spawn_unless_stopped,
};

enum ClaudeTerminal {
    Answer(String),
    RuntimeFailure(String),
    ForeignTool(String),
}

pub(super) struct ClaudeClient {
    child: Child,
    opened: bool,
    stdin: Option<ChildStdin>,
    lines: Lines<BufReader<ChildStdout>>,
    /// Names of the Butler tools offered this turn.
    tool_names: Vec<String>,
    /// Calls of other tools still waiting for a result, by `tool_use` id.
    foreign_calls: HashMap<String, String>,
}

impl ClaudeClient {
    pub(super) async fn run<H: ExternalToolHandler>(
        mut launch: ExternalLaunchConfig,
        context: &mut ExternalContext<'_, H>,
        exits: &ClaudeExits,
    ) -> Result<Option<PromptOutcome>, AgentLoopError> {
        // The session's earlier process may still be writing the file to resume.
        tokio::select! {
            biased;
            () = context.cancellation.cancelled() => return Err(turn_cancelled()),
            () = async {
                exits.gone(&launch.session_id).await;
                if let Some(source) = launch.stored_session.as_ref().and_then(|s| s.copy_of.as_deref()) {
                    exits.gone(source).await;
                }
            } => {}
        }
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
        match proves_min_version(&program, &launch.workspace_dir, context.cancellation).await? {
            None => return Ok(None),
            Some(false) => return Ok(Some(PromptOutcome::RuntimeFailure(version_required()))),
            Some(true) => {}
        }
        let following = [&launch.tool_output, &launch.earlier_output];
        let following: Vec<&str> = following
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect();
        loop {
            let Some(mut client) =
                Self::spawn(&program, &launch, &files, context.cancellation).await?
            else {
                return Ok(None);
            };
            let prompt = if launch.stored_session.is_some() {
                launch.resume_prompt.as_deref().unwrap_or(&launch.prompt)
            } else {
                &launch.prompt
            };
            let continued = launch
                .stored_session
                .as_ref()
                .filter(|session| session.copy_of.is_some())
                .map(|_| format!("{CONTINUED_NOTE}\n\n{prompt}"));
            match client
                .drive(continued.as_deref().unwrap_or(prompt), &following, context)
                .await
            {
                Ok(PromptOutcome::RuntimeFailure(_))
                    if !client.opened
                        && launch.resume_prompt.is_some()
                        && launch.stored_session.take().is_some() =>
                {
                    client.kill().await;
                }
                Ok(outcome) => {
                    drop(client.stdin.take());
                    exits.reap(&launch.session_id, client.child, client.lines);
                    return Ok(Some(outcome));
                }
                Err(error) => {
                    client.kill().await;
                    return Err(error);
                }
            }
        }
    }

    async fn spawn(
        program: &CliProgram,
        launch: &ExternalLaunchConfig,
        files: &ClaudeSessionFiles,
        cancellation: &CancellationToken,
    ) -> Result<Option<Self>, AgentLoopError> {
        let stderr = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(files.session_dir.join("claude.log"))
            .await
            .map_err(|error| propagated(io_err("external_agent_log_open_failed", error)))?
            .into_std()
            .await;
        let args = build_args(launch, &files.instructions_path);
        let mut command = program.command();
        command
            .args(&args)
            .current_dir(&launch.workspace_dir)
            .env("BUTLER_TURN_TOKEN", &launch.token)
            .envs(TURN_ENV)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::from(stderr))
            .kill_on_drop(true);
        let Some(mut child) =
            spawn_unless_stopped(&mut command, cancellation, &launch.turn_id).await?
        else {
            return Ok(None);
        };
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(propagated(BtccError::relayed(
                "external_agent_stdio_missing",
                "Claude CLI child stdio unavailable.",
            )));
        };
        Ok(Some(Self {
            child,
            opened: false,
            stdin: Some(stdin),
            lines: BufReader::new(stdout).lines(),
            tool_names: launch.tool_names.clone(),
            foreign_calls: HashMap::new(),
        }))
    }

    async fn drive<H: ExternalToolHandler>(
        &mut self,
        prompt: &str,
        following: &[&str],
        context: &mut ExternalContext<'_, H>,
    ) -> Result<PromptOutcome, AgentLoopError> {
        let mut stream = StreamAccumulator::new();
        let outcome = self.exchange(prompt, following, &mut stream, context).await;
        // A failed run leaves no answer behind. A stopped one keeps what was
        // said since the last tool call, as a direct model does.
        if outcome.is_err() && !context.cancellation.is_cancelled() {
            stream.discard(context.progress).await;
        }
        outcome
    }

    async fn exchange<H: ExternalToolHandler>(
        &mut self,
        prompt: &str,
        following: &[&str],
        stream: &mut StreamAccumulator,
        context: &mut ExternalContext<'_, H>,
    ) -> Result<PromptOutcome, AgentLoopError> {
        let message = user_message(prompt, following);
        match self.send_prompt(&message, context.cancellation).await {
            Err(AgentLoopError::Propagate(BtccError::Relayed {
                source: Some(source),
                ..
            })) if !context.cancellation.is_cancelled()
                && source
                    .downcast_ref::<io::Error>()
                    .is_some_and(|error| error.kind() == io::ErrorKind::BrokenPipe) =>
            {
                // Claude can report why it quit before it reads the first prompt.
            }
            written => written?,
        }
        loop {
            match next_child_event(&mut self.lines, context).await? {
                LoopStep::Cancelled => {
                    self.kill().await;
                    return Err(turn_cancelled());
                }
                LoopStep::Suspended(continuation) => {
                    self.abandon(stream, context.progress).await;
                    return Ok(PromptOutcome::Suspend(continuation));
                }
                LoopStep::Line(None) => {
                    stream.discard(context.progress).await;
                    return Ok(PromptOutcome::RuntimeFailure(
                        "Claude CLI closed stdout before returning a result.".to_owned(),
                    ));
                }
                LoopStep::Line(Some(raw)) => {
                    let Ok(parsed) = serde_json::from_str::<Value>(raw.trim()) else {
                        continue;
                    };
                    if let Some(id) = reply_id(&parsed)
                        && context.handler.reply_started(Some(id))
                    {
                        self.abandon(stream, context.progress).await;
                        return Ok(PromptOutcome::Waiting);
                    }
                    let terminal = self
                        .handle_message(
                            &parsed,
                            stream,
                            context.progress,
                            &mut context.session_refs,
                        )
                        .await?;
                    if let Some(terminal) = terminal
                        && let Some(outcome) = self.settle(terminal, stream, context).await?
                    {
                        return Ok(outcome);
                    }
                }
            }
        }
    }

    /// Writing a prompt is the model call: after a stop nothing is sent, and a
    /// blocked write does not hold the stop up.
    async fn send_prompt(
        &mut self,
        message: &Value,
        cancellation: &CancellationToken,
    ) -> Result<(), AgentLoopError> {
        tokio::select! {
            biased;
            () = cancellation.cancelled() => Err(turn_cancelled()),
            written = self.write_stdin_line(message) => written,
        }
    }

    /// What the program's `result` or a tool of its own means for the turn.
    /// `None`: the same process was asked to go on.
    async fn settle<H: ExternalToolHandler>(
        &mut self,
        terminal: ClaudeTerminal,
        stream: &mut StreamAccumulator,
        context: &mut ExternalContext<'_, H>,
    ) -> Result<Option<PromptOutcome>, AgentLoopError> {
        let answer = match terminal {
            ClaudeTerminal::Answer(answer) => answer,
            ClaudeTerminal::RuntimeFailure(message) => {
                stream.discard(context.progress).await;
                return Ok(Some(PromptOutcome::RuntimeFailure(message)));
            }
            ClaudeTerminal::ForeignTool(name) => {
                self.abandon(stream, context.progress).await;
                return Ok(Some(PromptOutcome::ForeignTool(name)));
            }
        };
        match check_unless_stopped(context, &answer).await? {
            AnswerCheck::Accepted(content) => {
                stream.complete(context.progress).await;
                Ok(Some(PromptOutcome::Answer(content)))
            }
            AnswerCheck::Continue(prompt) => {
                stream.reject(context.progress).await;
                *stream = StreamAccumulator::new();
                self.send_prompt(&user_message(&prompt, &[]), context.cancellation)
                    .await?;
                Ok(None)
            }
            // The process ends by itself, as after an answer, and saves its session.
            AnswerCheck::Wait => {
                stream.discard(context.progress).await;
                Ok(Some(PromptOutcome::Waiting))
            }
        }
    }

    /// Ends the process and drops what it streamed: the turn goes on later.
    async fn abandon(&mut self, stream: &StreamAccumulator, progress: &dyn AgentLoopProgress) {
        self.kill().await;
        stream.discard(progress).await;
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
                self.opened = true;
                Ok(None)
            }
            "assistant" => {
                self.observe_assistant(message, stream, progress).await;
                Ok(None)
            }
            "user" => Ok(self.observe_user(message).map(ClaudeTerminal::ForeignTool)),
            "result" => {
                if self.opened
                    && let Some(session_id) = non_empty_str(message.get("session_id"))
                {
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
                    // What was said before a tool call is no part of the answer.
                    stream.end_round(progress).await;
                    self.observe_tool_use(block);
                }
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

    async fn kill(&mut self) {
        drop(self.stdin.take());
        let _ = self.child.start_kill();
        let _ = self.child.wait().await;
    }
}

/// The stdin line of one user message: the prompt, then the blocks after it.
fn user_message(prompt: &str, following: &[&str]) -> Value {
    let content = if following.is_empty() {
        json!(prompt)
    } else {
        std::iter::once(prompt)
            .chain(following.iter().copied())
            .map(|text| json!({ "type": "text", "text": text }))
            .collect()
    };
    json!({ "type": "user", "message": { "role": "user", "content": content } })
}

/// The id of the model reply an `assistant` line belongs to; one reply arrives
/// as several lines with the same id.
fn reply_id(message: &Value) -> Option<&str> {
    (message["type"] == "assistant")
        .then(|| message.pointer("/message/id")?.as_str())
        .flatten()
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
