//! Claude CLI (`claude -p --input-format stream-json --output-format stream-json`) external runner.

use std::collections::HashMap;
use std::io;
use std::process::Stdio;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio_util::sync::CancellationToken;

use crate::btcc::{AgentLoopError, BtccError};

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
    PromptOutcome, check_unless_stopped, claude_may_run, io_err, next_child_event,
    printable_tool_name, spawn_unless_stopped, stop_code,
};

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
                    context.stream.discard();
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
                    self.kill().await;
                    return Ok(PromptOutcome::Suspend(continuation));
                }
                LoopStep::Line(None) => {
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
                        self.kill().await;
                        return Ok(PromptOutcome::Waiting);
                    }
                    if let Some(terminal) = self.handle_message(&parsed, context).await?
                        && let Some(outcome) = self.settle(terminal, context).await?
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

    /// `None`: the same process was asked to go on.
    async fn settle<H: ExternalToolHandler>(
        &mut self,
        terminal: PromptOutcome,
        context: &mut ExternalContext<'_, H>,
    ) -> Result<Option<PromptOutcome>, AgentLoopError> {
        context
            .stream
            .save_thinking(context.progress, context.model_ref)
            .await;
        let PromptOutcome::Answer(answer) = terminal else {
            if matches!(&terminal, PromptOutcome::ForeignTool(_)) {
                self.kill().await;
            }
            return Ok(Some(terminal));
        };
        match check_unless_stopped(context, &answer).await? {
            AnswerCheck::Accepted(content) => Ok(Some(PromptOutcome::Answer(content))),
            AnswerCheck::Continue(prompt) => {
                context.stream.reject();
                self.send_prompt(&user_message(&prompt, &[]), context.cancellation)
                    .await?;
                Ok(None)
            }
            // The process ends by itself, as after an answer, and saves its session.
            AnswerCheck::Wait => Ok(Some(PromptOutcome::Waiting)),
        }
    }

    async fn handle_message<H: ExternalToolHandler>(
        &mut self,
        message: &Value,
        context: &mut ExternalContext<'_, H>,
    ) -> Result<Option<PromptOutcome>, AgentLoopError> {
        match message["type"].as_str() {
            Some("system") if message["subtype"] == "init" => {
                // An older CLI ignores `onFailure`, so its hook would fail open.
                let version = message["claude_code_version"].as_str().unwrap_or_default();
                if !meets_min_version(version, CLAUDE_MIN_VERSION) {
                    self.kill().await;
                    return Ok(Some(PromptOutcome::RuntimeFailure(version_required())));
                }
                if let Some(session_id) = non_empty_str(message.get("session_id")) {
                    context.session_refs.persist(&session_id).await?;
                }
                self.opened = true;
            }
            Some("stream_event") if message["parent_tool_use_id"].is_null() => {
                observe_stream_event(&message["event"], context).await;
            }
            Some("assistant") if message["error"].is_null() => {
                self.observe_assistant(message, context).await;
            }
            Some("user") => return Ok(self.observe_user(message).map(PromptOutcome::ForeignTool)),
            Some("result") => {
                if self.opened
                    && let Some(session_id) = non_empty_str(message.get("session_id"))
                {
                    context.session_refs.persist(&session_id).await?;
                }
                if message["is_error"] == true && context.stream.is_cut() {
                    return Ok(Some(PromptOutcome::Stopped("provider_output_truncated")));
                }
                if let Some(code) = stop_code(&message["stop_reason"]) {
                    return Ok(Some(PromptOutcome::Stopped(code)));
                }
                let text = message["result"]
                    .as_str()
                    .unwrap_or_else(|| context.stream.last_text());
                return Ok(Some(if message["is_error"] == true {
                    PromptOutcome::RuntimeFailure(text.to_owned())
                } else {
                    PromptOutcome::Answer(context.stream.answer(text))
                }));
            }
            _ => {}
        }
        Ok(None)
    }

    async fn observe_assistant<H: ExternalToolHandler>(
        &mut self,
        message: &Value,
        context: &mut ExternalContext<'_, H>,
    ) {
        let Some(blocks) = content_blocks(message) else {
            return;
        };
        let stream = &mut context.stream;
        stream
            .next_reply(reply_id(message), context.progress, context.model_ref)
            .await;
        for block in blocks {
            match block["type"].as_str() {
                Some("text") => {
                    if let Some(text) = block["text"].as_str() {
                        if !text.is_empty() {
                            stream
                                .save_thinking(context.progress, context.model_ref)
                                .await;
                        }
                        stream.whole_text(text);
                    }
                }
                Some("thinking") => {
                    if let Some(text) = block["thinking"].as_str() {
                        stream.whole_thinking(text);
                    }
                }
                Some("tool_use") => {
                    if let Some(name) = block["name"].as_str() {
                        stream.stdout_call(
                            name.strip_prefix("mcp__butler__").unwrap_or(name),
                            block["input"].as_object(),
                        );
                        stream
                            .save_thinking(context.progress, context.model_ref)
                            .await;
                    }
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

async fn observe_stream_event<H>(event: &Value, context: &mut ExternalContext<'_, H>) {
    let stream = &mut context.stream;
    match event["type"].as_str() {
        Some("message_start") => {
            stream
                .next_reply(
                    event.pointer("/message/id").and_then(Value::as_str),
                    context.progress,
                    context.model_ref,
                )
                .await;
        }
        Some("content_block_start") => stream.reset_block(),
        Some("message_delta")
            if event.pointer("/delta/stop_reason").and_then(Value::as_str)
                == Some("max_tokens") =>
        {
            stream.cut();
        }
        Some("content_block_delta") => {
            let delta = &event["delta"];
            match delta["type"].as_str() {
                Some("text_delta") => {
                    if let Some(text) = delta["text"].as_str().filter(|text| !text.is_empty()) {
                        stream
                            .save_thinking(context.progress, context.model_ref)
                            .await;
                        stream.text(text);
                    }
                }
                Some("thinking_delta") => {
                    if let Some(text) = delta["thinking"].as_str() {
                        stream.thinking(text);
                    }
                }
                _ => {}
            }
        }
        _ => {}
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

/// One model reply arrives as several lines with the same id.
fn reply_id(message: &Value) -> Option<&str> {
    match message["type"].as_str() {
        Some("assistant") if message["error"].is_null() => message.pointer("/message/id")?.as_str(),
        Some("stream_event")
            if message["parent_tool_use_id"].is_null()
                && message.pointer("/event/type").and_then(Value::as_str)
                    == Some("message_start") =>
        {
            message.pointer("/event/message/id")?.as_str()
        }
        _ => None,
    }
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
