//! External agent loop driving Antigravity (`agy acp`) and Claude CLI (`claude`) over stdio
//! with Butler's per-turn MCP and PreToolUse hook endpoints.

mod acp;
mod acp_launch;
mod agy_models;
mod claude;
mod claude_exit;
mod claude_launch;
mod cli_path;
mod cli_status;
mod dialect;
mod handler;
mod one_shot;
mod registry;
mod reply_stream;
mod resume;
mod shared;

pub(in crate::btcc) use shared::copied_session_ref;

pub use crate::workspace::refresh_cli_search_path;
pub use agy_models::{AgyModel, agy_models, refresh_agy_models};
pub use cli_path::{CliProgram, cli_program};
pub use cli_status::{
    ExternalCliProbe, ExternalCliProbeStatus, external_cli_label, external_cli_min_version,
    probe_external_cli,
};
pub use one_shot::{OneShotAnswer, OneShotError, OneShotRequest, OneShotRunner};
pub use registry::{
    ExternalClassifyOutcome, ExternalToolDescriptor, ExternalTurnError, ExternalTurnRegistry,
};

use std::{future::Future, path::PathBuf, pin::Pin, sync::Arc};

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::btcc::{
    AgentLoop, AgentLoopError, AgentLoopProgress, AgentLoopResult, BtccError, BtccRepositories,
    RuntimeFailure, StateExecutionClaim, SuspensionReason, TurnRecord,
};
use crate::workspace::SessionBindingStore;

use super::{
    completion::{Ending, finish},
    contracts::{BatchDisposition, LoopPhase, ModelRoundTool},
    driver::{Invocation, answer::finish_stopped},
    guided_policy::GuidedPolicy,
    guided_ports::GuidedInvocation,
    ports::{ModelRoundPort, ProviderStreamObserver, propagated},
    state::{State, cancelled},
    stream_relay::{StreamRelay, run_with_relay},
    turn_binding::{GuidedTurnFactory, GuidedTurnStart},
};
use claude_exit::ClaudeExits;
use dialect::Dialect;
use handler::TurnToolHandler;
use registry::{RegistrationGuard, ToolRequest};
use reply_stream::ReplyStream;
use resume::ResolvedPrompt;
use shared::{ExternalContext, ExternalLaunchConfig, PromptOutcome, SessionRefStore};

/// Resolves the host's loopback gateway base URL for per-turn MCP callbacks.
pub type GatewayBaseUrlProvider = Arc<dyn Fn() -> Option<String> + Send + Sync>;

struct RunContext {
    dialect: Dialect,
    resolved: ResolvedPrompt,
    instructions: Option<String>,
    token: String,
    stream: ReplyStream,
}

/// Runs turns whose model provider is external (`agy` or `claude-subscription`).
pub struct ExternalAgentLoop {
    model: Arc<dyn ModelRoundPort>,
    execution_factory: Arc<dyn crate::btcc::model_route::ModelExecutionFactory>,
    factory: Arc<dyn GuidedTurnFactory>,
    registry: Arc<ExternalTurnRegistry>,
    bindings: SessionBindingStore,
    repositories: Arc<BtccRepositories>,
    data_root: PathBuf,
    gateway_base_url: GatewayBaseUrlProvider,
    one_shot: Arc<OneShotRunner>,
    claude_exits: ClaudeExits,
}

impl ExternalAgentLoop {
    #[expect(clippy::too_many_arguments, reason = "external loop dependencies")]
    pub fn new(
        model: Arc<dyn ModelRoundPort>,
        execution_factory: Arc<dyn crate::btcc::model_route::ModelExecutionFactory>,
        factory: Arc<dyn GuidedTurnFactory>,
        registry: Arc<ExternalTurnRegistry>,
        bindings: SessionBindingStore,
        repositories: Arc<BtccRepositories>,
        data_root: PathBuf,
        gateway_base_url: GatewayBaseUrlProvider,
        one_shot: Arc<OneShotRunner>,
    ) -> Self {
        Self {
            model,
            execution_factory,
            factory,
            registry,
            bindings,
            repositories,
            data_root,
            gateway_base_url,
            one_shot,
            claude_exits: ClaudeExits::default(),
        }
    }

    async fn run_bound(
        &self,
        mut input: Invocation<'_>,
        observer: Option<Arc<dyn ProviderStreamObserver>>,
    ) -> Result<AgentLoopResult, AgentLoopError> {
        let dialect =
            Dialect::from_provider(&input.turn.model_selection.provider).map_err(propagated)?;
        let guided_invocation = GuidedInvocation::from(&input);
        let mut prepared = input
            .policy
            .prepare(guided_invocation)
            .await
            .map_err(propagated)?;
        let tools = input
            .policy
            .resolve_tools(guided_invocation, &prepared.tools, LoopPhase::Working)
            .await
            .map_err(propagated)?
            .tools;
        let mut state = State::fresh(&mut prepared);
        let resolved =
            match resume::resolve_prompt(&mut input, &mut state, &prepared, &tools).await? {
                Ok(resolved) => resolved,
                Err(continuation) => {
                    return finish(&input, &state, Ending::AwaitAuthority(continuation)).await;
                }
            };
        let turn_id = &input.turn.turn_id;
        let (token, mut tool_rx) = self.registry.register(turn_id).map_err(propagated)?;
        let _guard = RegistrationGuard::new(self.registry.clone(), turn_id.clone());
        let run = RunContext {
            dialect,
            resolved,
            instructions: prepared.instructions.clone(),
            token,
            stream: ReplyStream::new(observer),
        };
        self.dispatch_dialect(&input, &mut state, &tools, run, &mut tool_rx)
            .await
    }

    async fn dispatch_dialect(
        &self,
        input: &Invocation<'_>,
        state: &mut State,
        tools: &[ModelRoundTool],
        run: RunContext,
        tool_rx: &mut mpsc::UnboundedReceiver<ToolRequest>,
    ) -> Result<AgentLoopResult, AgentLoopError> {
        let gateway_base_url = (self.gateway_base_url)().ok_or_else(|| {
            propagated(BtccError::relayed(
                "external_agent_gateway_unavailable",
                "Loopback gateway URL is unavailable for external turn MCP.",
            ))
        })?;
        let Some(workspace_dir) = input.policy.workspace_path() else {
            return finish_runtime_failure(
                input,
                state,
                "external_agent_workspace_unavailable",
                "Workspace path is unavailable for external agent turn.",
            )
            .await;
        };
        let session_refs = SessionRefStore::read(
            &self.bindings,
            &input.turn.session_id,
            &input.turn.model_selection.provider,
            &input.turn.turn_id,
        )
        .await?;
        let launch = ExternalLaunchConfig {
            workspace_dir,
            data_root: self.data_root.clone(),
            session_id: input.turn.session_id.clone(),
            turn_id: input.turn.turn_id.clone(),
            token: run.token,
            gateway_base_url,
            model: input.turn.model_selection.model.clone(),
            reasoning_effort: input.model_execution.selected_reasoning_effort(),
            instructions: run.instructions,
            stored_session: session_refs.current_session(&self.repositories).await?,
            prompt: run.resolved.prompt,
            resume_prompt: run.resolved.prompt_without_history,
            tool_output: run.resolved.tool_output,
            earlier_output: run.resolved.earlier_output,
            tool_names: tools.iter().map(|tool| tool.name.clone()).collect(),
        };
        let mut handler = TurnToolHandler {
            input,
            state,
            tools,
            reply: None,
            disposition: None,
        };
        let outcome = self
            .run_program(
                run.dialect,
                launch,
                &mut handler,
                tool_rx,
                session_refs,
                run.stream,
            )
            .await?;
        let Some(outcome) = outcome else {
            return finish_external_failure(
                input,
                state,
                "external_agent_not_found",
                run.dialect.not_found_message(),
            )
            .await;
        };
        finish_prompt_outcome(input, state, outcome).await
    }

    async fn run_program(
        &self,
        dialect: Dialect,
        launch: ExternalLaunchConfig,
        handler: &mut TurnToolHandler<'_, '_>,
        tool_rx: &mut mpsc::UnboundedReceiver<ToolRequest>,
        session_refs: SessionRefStore<'_>,
        stream: ReplyStream,
    ) -> Result<Option<PromptOutcome>, AgentLoopError> {
        let input = handler.input;
        let model_ref = input.model_execution.active_model_ref();
        let mut context = ExternalContext {
            tool_rx,
            handler: &mut *handler,
            progress: input.progress,
            model_ref: &model_ref,
            stream,
            cancellation: &input.cancellation,
            session_refs,
        };
        let outcome = dialect.run(launch, &mut context, &self.claude_exits).await;
        // The child work asked for goes on without the program.
        let outcome = match outcome {
            Ok(Some(PromptOutcome::RuntimeFailure(_) | PromptOutcome::Stopped(_)))
                if context.handler.disposition == Some(BatchDisposition::Wait) =>
            {
                Ok(Some(PromptOutcome::Waiting))
            }
            outcome => outcome,
        };
        context
            .stream
            .save_thinking(context.progress, context.model_ref)
            .await;
        // A failed run leaves no answer behind. A stopped one keeps what was
        // said since the last tool call, as a direct model does.
        match &outcome {
            Ok(Some(PromptOutcome::Answer(_))) => context.stream.delivered(),
            Ok(Some(PromptOutcome::Stopped(_))) => {}
            Err(_) if context.cancellation.is_cancelled() => {}
            _ => context.stream.discard(),
        }
        let outcome = outcome?;
        if matches!(
            outcome,
            Some(PromptOutcome::Answer(_) | PromptOutcome::Waiting)
        ) {
            self.one_shot.end_rest(&input.turn.model_selection.provider);
        }
        Ok(outcome)
    }
}

async fn finish_prompt_outcome(
    input: &Invocation<'_>,
    state: &mut State,
    outcome: PromptOutcome,
) -> Result<AgentLoopResult, AgentLoopError> {
    match outcome {
        PromptOutcome::Answer(text) => finish(input, state, Ending::Answer(text.trim())).await,
        PromptOutcome::Stopped(code) => finish_stopped(input, state, code).await,
        PromptOutcome::Suspend(continuation) => {
            finish(input, state, Ending::AwaitAuthority(continuation)).await
        }
        PromptOutcome::Waiting => {
            let reason = SuspensionReason::WaitingForWorker;
            finish(input, state, Ending::Suspend(reason)).await
        }
        PromptOutcome::RuntimeFailure(message) => {
            finish_external_failure(input, state, "external_agent_failed", message.trim()).await
        }
        PromptOutcome::ForeignTool(name) => {
            let provider = &input.turn.model_selection.provider;
            let label = external_cli_label(provider).unwrap_or(provider);
            let message = format!(
                "{label} used a tool outside Butler: {name}. The turn was stopped; that tool may already have run."
            );
            finish_runtime_failure(input, state, "external_agent_foreign_tool", &message).await
        }
    }
}

async fn finish_external_failure(
    input: &Invocation<'_>,
    state: &mut State,
    code: &str,
    message: &str,
) -> Result<AgentLoopResult, AgentLoopError> {
    let provider = &input.turn.model_selection.provider;
    if probe_external_cli(provider).await.status == ExternalCliProbeStatus::SignedOut {
        let label = external_cli_label(provider).unwrap_or(provider);
        return finish_runtime_failure(input, state, "external_agent_sign_in_required", label)
            .await;
    }
    finish_runtime_failure(input, state, code, message).await
}

async fn finish_runtime_failure(
    input: &Invocation<'_>,
    state: &mut State,
    code: &str,
    message: &str,
) -> Result<AgentLoopResult, AgentLoopError> {
    state.runtime_failure = Some(RuntimeFailure {
        code: code.to_owned(),
        retryable: false,
        status_code: None,
        cause: Some(message.to_owned()),
    });
    finish(input, state, Ending::Answer(message)).await
}

impl AgentLoop for ExternalAgentLoop {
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
            cancelled(&cancellation)?;
            let start = GuidedTurnStart {
                turn,
                claim,
                progress,
                base: self.model.as_ref(),
                cancellation: cancellation.clone(),
            };
            let mut owner = self
                .factory
                .bind_pre_model(start)
                .await
                .map_err(propagated)?;
            let inputs = owner.take_inputs().map_err(propagated)?;
            let policy = GuidedPolicy::bound(inputs.dependencies, inputs.authority_decision);
            let execution_input = crate::btcc::model_route::ModelExecutionInput {
                source_revision: inputs.source_revision,
                turn,
                claim,
                progress: owner.progress(),
                model_round_observer,
                cancellation: cancellation.clone(),
                base: owner.base(),
            };
            let execution = self
                .execution_factory
                .create(execution_input)
                .await
                .map_err(propagated)?;
            let input = Invocation {
                turn,
                #[cfg(feature = "test-support")]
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
                observer: None,
            };
            let relay = inputs.stream_relay;
            let observer = relay.as_ref().map(StreamRelay::observer);
            Box::pin(run_with_relay(
                relay,
                owner.progress(),
                self.run_bound(input, observer),
            ))
            .await
        })
    }
}
