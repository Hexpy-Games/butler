use std::future::Future;
use std::pin::Pin;

use tokio_util::sync::CancellationToken;

use super::contracts::{
    AgentLoopResult, AttemptHistory, ContinuationBudgetTransition, ModelRoundAcceptanceWrite,
    ModelRoundKey, ModelRouteEventWrite, PreparedTurn, ProgressWrite, RouteEventStatus,
    StateExecutionClaim, StopPersistenceOutcome, TurnRecord, TurnTransition,
};
use crate::btcc::{BtccError, TurnOutcome, TurnRequest};

/// A boxed turn-runtime port operation.
pub type PortFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, BtccError>> + Send + 'a>>;

/// Admission data can cross the SQLite lane; the conversation owner cannot.
pub struct PreparedExecution {
    pub turn: PreparedTurn,
    pub conversation: Box<dyn PreparedConversation>,
}

/// A waiting turn whose children are all terminal, with the result turn that answers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettledTurn {
    pub turn_id: String,
    pub answer_turn_id: Option<String>,
    /// The turn opened content from outside Butler midway.
    pub outside: Option<bool>,
}

pub trait TurnPreparation: Send + Sync {
    fn prepare(&self, request: TurnRequest) -> PortFuture<'_, PreparedExecution>;
    fn close_settled(&self, _session_id: &str, _settled: &[SettledTurn]) -> PortFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }
}

/// Owned by one prepared execution, including failure and suspension paths.
/// Drop releases local admission state; durable completion remains explicit.
pub trait PreparedConversation: Send + Sync {
    /// Records a runtime event in the turn's conversation projection.
    fn record_event<'a>(
        &'a self,
        event: &'a crate::btcc::RuntimeTurnEventInput,
    ) -> PortFuture<'a, ()>;
    /// Marks the turn's messages as content from outside Butler.
    fn mark_outside(&self, read_only: bool) -> PortFuture<'_, ()>;
    /// Finalizes the conversation turn with the turn outcome.
    fn complete(&self, outcome: TurnOutcome, outside: Option<bool>) -> PortFuture<'_, ()>;
    /// Finalizes the conversation turn as cancelled.
    fn cancel(&self) -> PortFuture<'_, ()>;
}

/// Each mutation represents the matching existing SQLite transaction boundary.
pub trait TurnStore: Send + Sync {
    /// The stored turn, admitting it first when new (`true` when admitted now).
    fn load_or_admit(&self, prepared: &PreparedTurn) -> PortFuture<'_, (TurnRecord, bool)>;
    /// The stored turn, if any.
    fn find_turn(&self, turn_id: &str) -> PortFuture<'_, Option<TurnRecord>>;
    /// Closes a committed turn whose reply cannot be delivered.
    fn close_undeliverable(&self, turn_id: &str) -> PortFuture<'_, bool>;
    /// Resumes a turn suspended on a decided authority request.
    fn resume_authority(&self, turn_id: &str) -> PortFuture<'_, Option<TurnRecord>>;
    /// Claims execution of the turn's active checkpoint for this runtime.
    fn acquire_state_claim(&self, turn: &TurnRecord) -> PortFuture<'_, StateExecutionClaim>;
    /// Commits a transition under the claim; contention is retryable.
    fn commit_transition(
        &self,
        turn: &TurnRecord,
        claim: &StateExecutionClaim,
        transition: &TurnTransition,
    ) -> Pin<Box<dyn Future<Output = Result<(), TransitionCommitError>> + Send + '_>>;
    /// Activates the turn's next checkpoint after a commit and returns the turn.
    fn activate_successor(&self, turn_id: &str) -> PortFuture<'_, TurnRecord>;
    /// Persists a stop request for the turn.
    fn stop(&self, turn_id: &str) -> PortFuture<'_, StopPersistenceOutcome>;
    /// Finds settled waiting turns in this session.
    fn settled_turns(&self, _session_id: &str) -> PortFuture<'_, Vec<SettledTurn>> {
        Box::pin(async { Ok(vec![]) })
    }
    /// Persists the terminal outcomes of settled waiting turns.
    fn close_settled(&self, _settled: Vec<SettledTurn>) -> PortFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }
    /// Finds sessions with waiting turns for recovery.
    fn waiting_sessions(&self) -> PortFuture<'_, Vec<String>> {
        Box::pin(async { Ok(vec![]) })
    }
    /// Records a model-route event under the turn claim.
    fn record_model_route_event(
        &self,
        write: ModelRouteEventWrite,
    ) -> PortFuture<'_, RouteEventStatus>;
    /// The attempt history of one round candidate.
    fn load_model_route_attempt_history(
        &self,
        key: ModelRoundKey,
    ) -> PortFuture<'_, AttemptHistory>;
    /// The durably accepted response of a round candidate (serialized `ModelRoundResult`).
    fn load_model_round_acceptance(
        &self,
        key: ModelRoundKey,
    ) -> PortFuture<'_, Option<crate::btcc::ModelRoundResult>>;
    /// Durably accepts a round's response.
    fn record_model_round_acceptance(&self, write: ModelRoundAcceptanceWrite)
    -> PortFuture<'_, ()>;
    /// Applies a continuation-budget event and returns the new budget state.
    fn transition_continuation_budget(
        &self,
        write: ContinuationBudgetTransition,
    ) -> PortFuture<'_, crate::btcc::TurnContinuationBudgetState>;
}

/// A turn transition could not be committed.
#[derive(Debug, thiserror::Error)]
pub enum TransitionCommitError {
    /// Another owner committed first; the caller retries.
    #[error("turn transition contention")]
    Contention,
    /// The commit failed.
    #[error(transparent)]
    Failure(BtccError),
}

/// Runs the model/tool loop of an admitted turn.
pub trait AgentLoop: Send + Sync {
    /// Runs the turn under its claim until it answers, suspends or fails.
    fn run<'a>(
        &'a self,
        turn: &'a TurnRecord,
        claim: &'a StateExecutionClaim,
        recovery_attempt: u32,
        progress: &'a dyn AgentLoopProgress,
        model_round_observer: &'a dyn crate::btcc::ModelRoundObserver,
        cancellation: CancellationToken,
    ) -> Pin<Box<dyn Future<Output = Result<AgentLoopResult, AgentLoopError>> + Send + 'a>>;
}

/// Publishes runtime progress events of a running turn.
pub trait AgentLoopProgress: Send + Sync {
    /// Publishes one progress event.
    fn emit(&self, event: crate::btcc::RuntimeTurnEventInput) -> PortFuture<'_, ()>;

    /// Whether this App turn may store display summaries at round completion.
    fn thinking_capture(&self) -> bool {
        false
    }

    /// Ephemeral user-facing summary line. Never append durable events or log its text.
    fn model_thinking(
        &self,
        _round_id: String,
        _stream_id: String,
        _line: Option<String>,
        _summary: Option<String>,
    ) -> PortFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }

    /// Ephemeral validated draft ops. Implementations must never append durable events.
    /// Gateway delivery is composed separately from the durable progress path.
    /// `call_id` is the provider's tool call id when known; an `end` op names
    /// its call only by it (with an empty `stream_id`).
    fn answer_blocks_draft(
        &self,
        _stream_id: String,
        _call_index: u64,
        _call_id: Option<String>,
        _ops: Vec<serde_json::Value>,
    ) -> PortFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }
}

/// The agent loop ended with an error.
#[derive(Debug, thiserror::Error)]
pub enum AgentLoopError {
    /// An integrity failure that ends the turn.
    #[error(transparent)]
    Propagate(BtccError),
    /// An operational failure recorded as the turn's runtime failure.
    #[error("{0}")]
    Runtime(crate::btcc::RuntimeFailure),
}

/// Inserts a turn's delivered answer into the canonical conversation.
pub trait CanonicalMessageStore: Send + Sync {
    /// Inserts the turn's outbox content and returns the assistant message id.
    fn insert(&self, turn: &TurnRecord) -> PortFuture<'_, String>;
}

/// Durable progress events of turns.
pub trait ProgressEventRepository: Send + Sync {
    /// Publishes a live summary line without persistence.
    fn model_thinking(&self, _payload: serde_json::Value) {}
    /// Publishes a validated ephemeral draft, bypassing durable progress.
    fn answer_blocks_draft(&self, _payload: serde_json::Value) {}
    /// Appends one progress event.
    fn append(&self, write: ProgressWrite) -> PortFuture<'_, ()>;
    /// Where the turn's progress was first published, if anywhere.
    fn first_destination(
        &self,
        turn_id: &str,
    ) -> PortFuture<'_, Option<crate::btcc::ProgressDestination>>;
}

/// Waits for storage to accept writes again after contention.
pub trait StorageReadiness: Send + Sync {
    /// Resolves when storage is ready or the cancellation fires.
    fn wait(&self, cancellation: CancellationToken) -> PortFuture<'_, ()>;
}

/// Owners the turn host closes when it shuts down.
pub trait HostDependencies: Send + Sync {
    /// Closes the owners after every active turn settled.
    fn close(&self) -> PortFuture<'_, ()>;
}
