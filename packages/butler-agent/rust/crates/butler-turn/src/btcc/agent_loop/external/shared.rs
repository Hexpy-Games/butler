//! Dialect-neutral event loop, stream accumulator, session-ref persistence, and launch types.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

use serde_json::{Map, Value};
use tokio::io::{BufReader, Lines};
use tokio::process::ChildStdout;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::btcc::{AgentLoopError, AgentLoopProgress, BtccError, RuntimeTurnEventInput};
use crate::workspace::SessionBindingStore;

use super::super::continuation::AuthorityLoopContinuation;
use super::super::ports::propagated;
use super::registry::ToolRequest;

pub(super) trait ExternalToolHandler: Send {
    fn handle<'a>(
        &'a mut self,
        request: ToolRequest,
        pending_suspension: &'a mut Option<Box<AuthorityLoopContinuation>>,
    ) -> Pin<Box<dyn Future<Output = Result<(), AgentLoopError>> + Send + 'a>>;
}

pub(super) enum PromptOutcome {
    Answer(String),
    Suspend(Box<AuthorityLoopContinuation>),
    RuntimeFailure(String),
}

pub(super) struct SessionRefStore<'a> {
    pub bindings: &'a SessionBindingStore,
    pub butler_session_id: &'a str,
    pub stored_session_id: Option<String>,
}

impl SessionRefStore<'_> {
    /// Persists the external runner's session id as soon as the dialect learns it.
    pub(super) async fn persist(&mut self, session_id: &str) -> Result<(), AgentLoopError> {
        let trimmed = session_id.trim();
        if trimmed.is_empty() || self.stored_session_id.as_deref() == Some(trimmed) {
            return Ok(());
        }
        self.bindings
            .update_provider_thread_ref(self.butler_session_id, Some(trimmed))
            .await
            .map_err(|error| propagated(BtccError::from(error)))?;
        self.stored_session_id = Some(trimmed.to_owned());
        Ok(())
    }
}

pub(super) struct ExternalContext<'a, H> {
    pub tool_rx: &'a mut mpsc::UnboundedReceiver<ToolRequest>,
    pub handler: &'a mut H,
    pub progress: &'a dyn AgentLoopProgress,
    pub cancellation: &'a CancellationToken,
    pub session_refs: SessionRefStore<'a>,
    pub pending_suspension: Option<Box<AuthorityLoopContinuation>>,
}

impl<H> ExternalContext<'_, H> {
    pub(super) fn take_pending_suspension(&mut self) -> Option<Box<AuthorityLoopContinuation>> {
        self.pending_suspension.take()
    }
}

pub(super) struct ExternalLaunchConfig {
    pub workspace_dir: PathBuf,
    pub data_root: PathBuf,
    pub session_id: String,
    pub turn_id: String,
    pub token: String,
    pub gateway_base_url: String,
    pub model: String,
    pub instructions: Option<String>,
    pub stored_session_id: Option<String>,
    pub prompt: String,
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
        if let Some(continuation) = context.take_pending_suspension() {
            return Ok(LoopStep::Suspended(continuation));
        }
        tokio::select! {
            biased;
            () = context.cancellation.cancelled() => {
                if let Some(continuation) = context.take_pending_suspension() {
                    return Ok(LoopStep::Suspended(continuation));
                }
                return Ok(LoopStep::Cancelled);
            }
            line = lines.next_line() => {
                if let Some(continuation) = context.take_pending_suspension() {
                    return Ok(LoopStep::Suspended(continuation));
                }
                let line = line.map_err(|error| {
                    propagated(io_err("external_agent_read_failed", error))
                })?;
                return Ok(LoopStep::Line(line));
            }
            request = context.tool_rx.recv() => {
                if let Some(request) = request {
                    context
                        .handler
                        .handle(request, &mut context.pending_suspension)
                        .await?;
                    if let Some(continuation) = context.take_pending_suspension() {
                        return Ok(LoopStep::Suspended(continuation));
                    }
                }
            }
        }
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
            stream_id: format!("ext-stream-{}", uuid::Uuid::new_v4()),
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

    pub(super) async fn discard(&self, progress: &dyn AgentLoopProgress) {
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

pub(super) async fn emit_event(
    progress: &dyn AgentLoopProgress,
    kind: &str,
    payload: Map<String, Value>,
) {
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
