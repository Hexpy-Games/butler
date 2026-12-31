//! Dialect-neutral event loop, stream accumulator, session-ref persistence, and launch types.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::io::{BufReader, Lines};
use tokio::process::{Child, ChildStdout, Command};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::btcc::{
    AgentLoopError, AgentLoopProgress, BtccCode, BtccError, BtccRepositories, ReasoningEffort,
    RuntimeTurnEventInput,
};
use crate::workspace::SessionBindingStore;

use super::super::continuation::AuthorityLoopContinuation;
use super::super::ports::propagated;
use super::super::state::cancelled;
use super::dialect::Dialect;
use super::registry::ToolRequest;

pub(super) enum ToolDispatchOutcome {
    Continue,
    Suspend(Box<AuthorityLoopContinuation>),
}

/// What becomes of a finished answer.
pub(super) enum AnswerCheck {
    Accepted(String),
    /// The program is asked to go on, with this prompt.
    Continue(String),
    /// The turn waits for child work instead of answering.
    Wait,
}

pub(super) type HandlerFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, AgentLoopError>> + Send + 'a>>;

pub(super) trait ExternalToolHandler: Send {
    /// Output of a reply was read; claude names it, agy does not. claude has
    /// then saved the results of every earlier reply. Returns whether the turn
    /// now waits for child work, so nothing of this reply counts.
    fn reply_started(&mut self, message_id: Option<&str>) -> bool;

    fn check_answer<'a>(&'a mut self, text: &'a str) -> HandlerFuture<'a, AnswerCheck>;

    fn handle(&mut self, request: ToolRequest) -> HandlerFuture<'_, ToolDispatchOutcome>;
}

pub(super) enum PromptOutcome {
    Answer(String),
    Suspend(Box<AuthorityLoopContinuation>),
    /// The turn waits for child work it started.
    Waiting,
    RuntimeFailure(String),
    /// The program ran a tool Butler did not offer.
    ForeignTool(String),
}

#[derive(Deserialize, Serialize)]
struct SessionRef {
    session: String,
    turn: String,
    /// Every turn in the program session was resumed under the visibility rule.
    #[serde(default)]
    checked: bool,
    /// The Butler session whose Claude session `session` still is.
    /// The first run copies it instead of continuing it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    copy_of: Option<String>,
}

pub(super) struct StoredSession {
    pub id: String,
    pub copy_of: Option<String>,
}

type SessionRefs = BTreeMap<String, SessionRef>;

fn parse_session_refs(value: Option<&str>) -> SessionRefs {
    value
        .and_then(|value| serde_json::from_str(value).ok())
        .unwrap_or_default()
}

fn serialize_session_refs(refs: &SessionRefs) -> Result<String, AgentLoopError> {
    serde_json::to_string(refs).map_err(|error| {
        propagated(BtccError::relay(
            "external_session_refs_encode_failed",
            error.to_string(),
            error,
        ))
    })
}

pub(in crate::btcc) fn copied_session_ref(
    stored: Option<&str>,
    provider: &str,
    from_session: &str,
    last_turn: &str,
    turn: &str,
) -> Option<String> {
    if !Dialect::from_provider(provider).ok()?.copies_sessions() {
        return None;
    }
    let entry = parse_session_refs(stored).remove(provider)?;
    if !entry.checked || entry.turn != last_turn {
        return None;
    }
    serialize_session_refs(&BTreeMap::from([(
        provider.to_owned(),
        SessionRef {
            session: entry.session,
            turn: turn.to_owned(),
            checked: true,
            copy_of: Some(entry.copy_of.unwrap_or_else(|| from_session.to_owned())),
        },
    )]))
    .ok()
}

pub(super) struct SessionRefStore<'a> {
    bindings: &'a SessionBindingStore,
    butler_session_id: &'a str,
    provider: &'a str,
    turn_id: &'a str,
    refs: SessionRefs,
}

impl<'a> SessionRefStore<'a> {
    pub(super) async fn read(
        bindings: &'a SessionBindingStore,
        butler_session_id: &'a str,
        provider: &'a str,
        turn_id: &'a str,
    ) -> Result<Self, AgentLoopError> {
        let stored = bindings
            .get_by_session_id(butler_session_id)
            .await
            .map_err(|error| propagated(BtccError::from(error)))?
            .and_then(|record| record.provider_thread_ref);
        Ok(Self {
            bindings,
            butler_session_id,
            provider,
            turn_id,
            refs: parse_session_refs(stored.as_deref()),
        })
    }

    pub(super) async fn current_session(
        &self,
        repositories: &BtccRepositories,
    ) -> Result<Option<StoredSession>, AgentLoopError> {
        let Some(entry) = self.refs.get(self.provider) else {
            return Ok(None);
        };
        let current = entry.turn == self.turn_id
            || entry.checked
                && repositories
                    .visible_previous_turn_id(self.butler_session_id, self.turn_id)
                    .await
                    .map_err(propagated)?
                    .as_deref()
                    == Some(entry.turn.as_str());
        Ok(current.then(|| StoredSession {
            id: entry.session.clone(),
            copy_of: entry.copy_of.clone(),
        }))
    }

    /// Persists the external runner's session id as soon as the dialect learns it.
    pub(super) async fn persist(&mut self, session_id: &str) -> Result<(), AgentLoopError> {
        let trimmed = session_id.trim();
        if trimmed.is_empty()
            || self.refs.get(self.provider).is_some_and(|entry| {
                entry.session == trimmed && entry.turn == self.turn_id && entry.copy_of.is_none()
            })
        {
            return Ok(());
        }
        let checked = !self
            .refs
            .get(self.provider)
            .is_some_and(|entry| entry.turn == self.turn_id && !entry.checked);
        self.refs.insert(
            self.provider.to_owned(),
            SessionRef {
                session: trimmed.to_owned(),
                turn: self.turn_id.to_owned(),
                checked,
                copy_of: None,
            },
        );
        let encoded = serialize_session_refs(&self.refs)?;
        self.bindings
            .update_provider_thread_ref(self.butler_session_id, Some(&encoded))
            .await
            .map_err(|error| propagated(BtccError::from(error)))?;
        Ok(())
    }
}

pub(super) struct ExternalContext<'a, H> {
    pub tool_rx: &'a mut mpsc::UnboundedReceiver<ToolRequest>,
    pub handler: &'a mut H,
    pub progress: &'a dyn AgentLoopProgress,
    pub cancellation: &'a CancellationToken,
    pub session_refs: SessionRefStore<'a>,
}

pub(super) struct ExternalLaunchConfig {
    pub workspace_dir: PathBuf,
    pub data_root: PathBuf,
    pub session_id: String,
    pub turn_id: String,
    pub token: String,
    pub gateway_base_url: String,
    pub model: String,
    pub reasoning_effort: ReasoningEffort,
    pub instructions: Option<String>,
    pub stored_session: Option<StoredSession>,
    pub prompt: String,
    pub resume_prompt: Option<String>,
    pub tool_output: Option<String>,
    /// Read by claude only; see [`super::resume::RanCalls`].
    pub earlier_output: Option<String>,
    /// Names of the Butler tools offered this turn.
    pub tool_names: Vec<String>,
}

/// Starts an external CLI for a turn, unless the turn was stopped; nothing is
/// awaited between that check and the spawn. `None`: the program is not there.
pub(super) async fn spawn_unless_stopped(
    command: &mut Command,
    cancellation: &CancellationToken,
    turn_id: &str,
) -> Result<Option<Child>, AgentLoopError> {
    #[cfg(feature = "e2e-fixtures")]
    crate::btcc::pause_for_test("external_start", turn_id).await;
    #[cfg(not(feature = "e2e-fixtures"))]
    let _ = turn_id;
    cancelled(cancellation)?;
    match command.spawn() {
        Ok(child) => {
            // Reached only if the program was started: a test that stops the
            // turn first asserts it never is.
            #[cfg(feature = "e2e-fixtures")]
            crate::btcc::pause_for_test("external_started", turn_id).await;
            Ok(Some(child))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(propagated(io_err("external_agent_spawn_failed", error))),
    }
}

pub(super) enum LoopStep {
    Line(Option<String>),
    Cancelled,
    Suspended(Box<AuthorityLoopContinuation>),
}

/// Polls cancellation, child stdout lines, and incoming MCP/hook tool requests in one loop.
/// Reads ready stdout lines before dispatching a tool request so protocol headers flushed
/// before a synchronous hook call (such as `system/init`) are observed before suspension.
pub(super) async fn next_child_event<H: ExternalToolHandler>(
    lines: &mut Lines<BufReader<ChildStdout>>,
    context: &mut ExternalContext<'_, H>,
) -> Result<LoopStep, AgentLoopError> {
    loop {
        tokio::select! {
            biased;
            () = context.cancellation.cancelled() => {
                return Ok(LoopStep::Cancelled);
            }
            line = lines.next_line() => {
                let line = line.map_err(|error| {
                    propagated(io_err("external_agent_read_failed", error))
                })?;
                return Ok(LoopStep::Line(line));
            }
            request = context.tool_rx.recv() => {
                if let Some(request) = request
                    && let ToolDispatchOutcome::Suspend(continuation) =
                        context.handler.handle(request).await?
                {
                    return Ok(LoopStep::Suspended(continuation));
                }
            }
        }
    }
}

/// Checks a finished answer; a stop ends the check.
pub(super) async fn check_unless_stopped<H: ExternalToolHandler>(
    context: &mut ExternalContext<'_, H>,
    answer: &str,
) -> Result<AnswerCheck, AgentLoopError> {
    tokio::select! {
        biased;
        () = context.cancellation.cancelled() => {
            Err(propagated(super::super::invalid_contract(BtccCode::TurnCancelled)))
        }
        checked = context.handler.check_answer(answer) => checked,
    }
}

pub(super) struct StreamAccumulator {
    stream_id: String,
    sequence: u64,
    pub text: String,
}

impl StreamAccumulator {
    pub(super) fn new() -> Self {
        Self {
            stream_id: new_stream_id(),
            sequence: 0,
            text: String::new(),
        }
    }

    pub(super) async fn push_delta(&mut self, delta: &str, progress: &dyn AgentLoopProgress) {
        if delta.is_empty() {
            return;
        }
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

    pub(super) async fn complete(&self, progress: &dyn AgentLoopProgress) {
        let payload = Map::from_iter([
            ("streamId".into(), self.stream_id.clone().into()),
            ("status".into(), "completed".into()),
        ]);
        emit_event(progress, "model.stream.completed", payload).await;
    }

    /// The text streamed so far led to a tool call: the App drops it, and what
    /// follows is a new stream. `text` keeps it all.
    pub(super) async fn end_round(&mut self, progress: &dyn AgentLoopProgress) {
        if self.sequence == 0 {
            return;
        }
        self.discard(progress).await;
        // Identical events are stored once, so the next discard needs its own id.
        self.stream_id = new_stream_id();
        self.sequence = 0;
    }

    pub(super) async fn discard(&self, progress: &dyn AgentLoopProgress) {
        self.drop_stream(None, progress).await;
    }

    /// Discards an answer Butler sent back, so the App clears its text now.
    pub(super) async fn reject(&self, progress: &dyn AgentLoopProgress) {
        self.drop_stream(Some("answer_rejected"), progress).await;
    }

    async fn drop_stream(&self, reason: Option<&str>, progress: &dyn AgentLoopProgress) {
        if self.sequence == 0 {
            return;
        }
        let mut payload = Map::from_iter([
            ("streamId".into(), self.stream_id.clone().into()),
            ("status".into(), "discarded".into()),
        ]);
        if let Some(reason) = reason {
            payload.insert("reason".into(), reason.into());
        }
        emit_event(progress, "model.stream.completed", payload).await;
    }
}

fn new_stream_id() -> String {
    format!("ext-stream-{}", uuid::Uuid::new_v4())
}

async fn emit_event(progress: &dyn AgentLoopProgress, kind: &str, payload: Map<String, Value>) {
    let mut event = RuntimeTurnEventInput::new(kind);
    event.payload = Some(payload);
    let _ = progress.emit(event).await;
}

pub(super) fn io_err(code: &'static str, error: std::io::Error) -> BtccError {
    BtccError::relay(code, error.to_string(), error)
}

pub(super) fn sanitize_session_segment(session_id: &str) -> String {
    let allowed =
        |character: char| character.is_ascii_alphanumeric() || character == '-' || character == '_';
    let segment: String = session_id
        .chars()
        .map(|character| if allowed(character) { character } else { '_' })
        .collect();
    if segment.is_empty() {
        "session".to_owned()
    } else {
        segment
    }
}

/// Whether `name` is exactly `prefix` followed by one of the offered tools.
pub(super) fn is_butler_tool<'a>(
    name: &str,
    prefix: &str,
    offered: impl IntoIterator<Item = &'a String>,
) -> bool {
    name.strip_prefix(prefix)
        .is_some_and(|tool| offered.into_iter().any(|name| name == tool))
}

/// Whether the Claude CLI may run `name`: an offered Butler tool, or
/// `ToolSearch`, which only loads tool definitions.
pub(super) fn claude_may_run<'a>(
    name: &str,
    offered: impl IntoIterator<Item = &'a String>,
) -> bool {
    name == "ToolSearch" || is_butler_tool(name, "mcp__butler__", offered)
}

/// A foreign tool name made safe to put in a message.
pub(super) fn printable_tool_name(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric() || "_-.:/".contains(*c))
        .take(120)
        .collect()
}
