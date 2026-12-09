//! Selects the external agent loop for external providers (`agy`, `claude-subscription`)
//! and the native loop otherwise.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use butler_turn::btcc::{
    AgentLoop, AgentLoopError, AgentLoopProgress, AgentLoopResult, ModelRoundObserver,
    StateExecutionClaim, TurnRecord,
};
use tokio_util::sync::CancellationToken;

pub(super) struct SelectingAgentLoop {
    pub(super) native: Arc<dyn AgentLoop>,
    pub(super) external: Arc<dyn AgentLoop>,
}

impl AgentLoop for SelectingAgentLoop {
    fn run<'a>(
        &'a self,
        turn: &'a TurnRecord,
        claim: &'a StateExecutionClaim,
        recovery_attempt: u32,
        progress: &'a dyn AgentLoopProgress,
        model_round_observer: &'a dyn ModelRoundObserver,
        cancellation: CancellationToken,
    ) -> Pin<Box<dyn Future<Output = Result<AgentLoopResult, AgentLoopError>> + Send + 'a>> {
        let target = if matches!(
            turn.model_selection.provider.as_str(),
            "agy" | "claude-subscription"
        ) {
            &self.external
        } else {
            &self.native
        };
        target.run(
            turn,
            claim,
            recovery_attempt,
            progress,
            model_round_observer,
            cancellation,
        )
    }
}
