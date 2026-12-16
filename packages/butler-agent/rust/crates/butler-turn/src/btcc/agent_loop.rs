//! BTCC-owned semantic model/tool loop.

mod answer_prose;
mod browser_context;
pub(crate) mod command_timing;
mod completion;
mod continuation;
/// Model-round, tool and continuation contracts of the loop.
pub mod contracts;
mod driver;
mod external;
mod guided_policy;
/// The ports a guided turn is composed of.
pub mod guided_ports;
mod guided_types;
mod hooks;
mod model_round;
pub mod operation_result_replay;
mod ports;
mod progress;
mod run_limits;
pub(crate) use progress::{authority_batch, authority_cancellation_events};
mod answer_join;
mod state;
mod stream_relay;
mod thinking_line;
mod tool_batch;

/// Tells delegated roles how to return an unavailable capability to their parent.
pub const CAPABILITY_HANDOFF_HINT: &str = "If this step needs a tool you do not have, end with record_work_disposition blocked and capability_handoff={code:capability_unavailable_in_child,requested_action:{tool_name,arguments}}.";
mod turn_binding;

#[cfg(any(test, feature = "test-support"))]
pub mod fixture_binding;

use crate::btcc::BtccCode;
pub use contracts::{
    AdmittedModelSelection, ButlerContext, EmptyResponsePolicy, ExecutionPolicy, SemanticTurn,
    TrackingMode,
};
pub use external::{
    AgyModel, CliProgram, ExternalAgentLoop, ExternalClassifyOutcome, ExternalCliProbe,
    ExternalCliProbeStatus, ExternalToolDescriptor, ExternalTurnError, ExternalTurnRegistry,
    GatewayBaseUrlProvider, agy_models, cli_program, external_cli_label, external_cli_min_version,
    probe_external_cli, refresh_agy_models, refresh_cli_search_path,
};
pub use stream_relay::{AnswerBlocksStreamPort, StreamRelay};
pub use turn_binding::{BoundGuidedTurn, GuidedTurnFactory, GuidedTurnInputs, GuidedTurnStart};

#[cfg(test)]
mod failure_tests;
#[cfg(any(test, feature = "test-support"))]
mod guided_fixture;
#[cfg(test)]
mod outcome_tests;
#[cfg(test)]
mod round_contract_tests;
#[cfg(any(test, feature = "test-support"))]
pub mod test_data;
#[cfg(any(test, feature = "test-support"))]
mod test_execution;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
#[cfg(test)]
pub(crate) mod tests;

use std::sync::Arc;
use std::{future::Future, pin::Pin};

use tokio_util::sync::CancellationToken;

use crate::btcc::{
    AgentLoop, AgentLoopError, AgentLoopProgress, AgentLoopResult, BtccError, StateExecutionClaim,
    TurnRecord,
};

pub use continuation::{
    ActivityGroup, AuthorityLoopContinuation, GuidedActivityBinding, GuidedActivitySnapshot,
    GuidedPresentation, PendingTool,
};
pub use contracts::{
    AcceptedCheckpoint, AuthorityDecision, BatchDisposition, BoundedContinuationEnvelope,
    BoundedEnvelopeV1, CandidateDisposition, ContextMessages, ContextProjection,
    ContextProjectionInput, ContextProjectionRebaseIdentity, ContextProjectionRebaseV1,
    ContextRebase, LoopPhase, ModelRoundMessage, ModelRoundRequest, ModelRoundResult,
    ModelRoundRole, ModelRoundTool, ModelRoundToolCall, ModelStop, ProviderIdentity,
    RollingContextV1, SteeringObservation, TextCallDisposition, ToolCallOrigin, ToolChoice,
    ToolOutcome, ToolResult, ToolSurface, UsageAttribution,
};
pub use guided_ports::{
    AuthorityPort, ContextPort, FinalSynthesis, GuidedHookBinding, GuidedInvocation,
    GuidedPolicyDependencies, JournalCloseout, JournalPort, PromptImages, PromptPort,
    RenderedGuidedPrompt, RoundRequestOptions, ToolPort, TurnContextProjection, TurnSteeringPort,
    WorkFinalState, WorkPort,
};
pub use hooks::{nested_post_tool, nested_pre_tool};
#[cfg(any(test, feature = "test-support"))]
pub use operation_result_replay::OperationResultReference;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use operation_result_replay::TurnWorkScopePort;
pub use operation_result_replay::{
    ExactResultReplaySelection, OperationResultMessageReferences, OperationResultReplayFactory,
    OperationResultRuntime, OperationResultRuntimeFactory, OperationResultScope, ReplayMode,
    latest_work_anchor_indices,
};
pub(crate) use ports::NoopModelRoundObserver;
/// The round observer for turns nothing observes.
pub static NOOP_MODEL_ROUND_OBSERVER: NoopModelRoundObserver = NoopModelRoundObserver;
pub use ports::{
    AgentLoopObserver, ContextProjectionError, ModelRoundError, ModelRoundObserver, ModelRoundPort,
    ProviderBodyAdmissionPort, ProviderStreamObserver, ToolExecutionError,
    VerifiedImagePayloadPort,
};

use driver::run;

/// The agent loop used in production: binds a guided turn, routes its model and runs the loop.
pub struct ProductionAgentLoop {
    model: Arc<dyn ModelRoundPort>,
    execution_factory: Arc<dyn crate::btcc::model_route::ModelExecutionFactory>,
    factory: Arc<dyn GuidedTurnFactory>,
    observer: Option<Arc<dyn AgentLoopObserver>>,
}

impl ProductionAgentLoop {
    /// A loop over the model port, route execution factory and guided turn factory.
    pub fn native(
        model: Arc<dyn ModelRoundPort>,
        execution_factory: Arc<dyn crate::btcc::model_route::ModelExecutionFactory>,
        factory: Arc<dyn GuidedTurnFactory>,
        observer: Option<Arc<dyn AgentLoopObserver>>,
    ) -> Self {
        Self {
            model,
            execution_factory,
            factory,
            observer,
        }
    }
}

impl AgentLoop for ProductionAgentLoop {
    fn run<'a>(
        &'a self,
        turn: &'a TurnRecord,
        claim: &'a StateExecutionClaim,
        recovery_attempt: u32,
        progress: &'a dyn AgentLoopProgress,
        model_round_observer: &'a dyn crate::btcc::ModelRoundObserver,
        cancellation: CancellationToken,
    ) -> Pin<Box<dyn Future<Output = Result<AgentLoopResult, AgentLoopError>> + Send + 'a>> {
        Box::pin(async move {
            let Self {
                model,
                execution_factory,
                factory,
                observer,
            } = self;
            let mut owner = factory
                .bind_pre_model(GuidedTurnStart {
                    turn,
                    claim,
                    progress,
                    base: model.as_ref(),
                    cancellation: cancellation.clone(),
                })
                .await
                .map_err(AgentLoopError::Propagate)?;
            let inputs = owner.take_inputs().map_err(AgentLoopError::Propagate)?;
            let policy =
                guided_policy::GuidedPolicy::bound(inputs.dependencies, inputs.authority_decision);
            let execution = execution_factory
                .create(crate::btcc::model_route::ModelExecutionInput {
                    source_revision: inputs.source_revision,
                    turn,
                    claim,
                    progress: owner.progress(),
                    model_round_observer,
                    cancellation: cancellation.clone(),
                    base: owner.base(),
                })
                .await
                .map_err(AgentLoopError::Propagate)?;
            let looped = run(driver::Invocation {
                turn,
                #[cfg(any(test, feature = "test-support"))]
                claim,
                recovery_attempt,
                progress: owner.progress(),
                model_round_observer,
                semantic: inputs.semantic,
                cancellation,
                model: execution.routed(),
                model_execution: execution.as_ref(),
                policy: &policy,
                operation_results: inputs.operation_results.as_deref(),
                budget: inputs.budget,
                observer: observer.as_deref(),
            });
            let Some(relay) = inputs.stream_relay else {
                return looped.await;
            };
            let done = CancellationToken::new();
            let (result, ()) = tokio::join!(
                async {
                    let result = looped.await;
                    done.cancel();
                    result
                },
                relay.publish(owner.progress(), done.clone())
            );
            result
        })
    }
}

fn invalid_contract(code: BtccCode) -> BtccError {
    BtccError::detected(code, code.as_str())
}
