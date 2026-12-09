//! External agent loop driving Antigravity (`agy acp`) over stdio with Butler's per-turn MCP endpoint.

mod acp;
mod registry;
mod resume;

pub use registry::{ExternalToolDescriptor, ExternalTurnError, ExternalTurnRegistry};

use std::{
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
};

use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::btcc::{
    AgentLoop, AgentLoopError, AgentLoopProgress, AgentLoopResult, BtccError, RuntimeFailure,
    StateExecutionClaim, TurnRecord,
};
use crate::workspace::SessionBindingStore;

use super::{
    completion::{Ending, finish},
    contracts::{LoopPhase, ModelRoundTool, ModelRoundToolCall, ToolCallOrigin},
    driver::Invocation,
    guided_policy::GuidedPolicy,
    guided_ports::GuidedInvocation,
    ports::{ModelRoundPort, propagated},
    state::{State, cancelled},
    turn_binding::{GuidedTurnFactory, GuidedTurnStart},
};
use acp::{
    AcpClient, AcpContext, AcpSessionConfig, ExternalToolHandler, PromptOutcome,
    ToolDispatchOutcome,
};
use registry::{RegistrationGuard, ToolRequest};

const APPROVAL_WAIT_TEXT: &str =
    "Waiting for the user's approval. Stop now; this conversation resumes after the decision.";
const AGY_NOT_FOUND_MESSAGE: &str = "Antigravity (agy) was not found.";

/// Resolves the host's loopback gateway base URL for per-turn MCP callbacks.
pub type GatewayBaseUrlProvider = Arc<dyn Fn() -> Option<String> + Send + Sync>;

struct TurnLaunch<'a> {
    prompt: &'a str,
    token: String,
    session_dir: PathBuf,
}

/// Runs turns whose model provider is external (`agy`) through `agy acp` and Butler's tool path.
pub struct ExternalAgentLoop {
    model: Arc<dyn ModelRoundPort>,
    execution_factory: Arc<dyn crate::btcc::model_route::ModelExecutionFactory>,
    factory: Arc<dyn GuidedTurnFactory>,
    registry: Arc<ExternalTurnRegistry>,
    bindings: SessionBindingStore,
    data_root: PathBuf,
    gateway_base_url: GatewayBaseUrlProvider,
}

impl ExternalAgentLoop {
    pub fn new(
        model: Arc<dyn ModelRoundPort>,
        execution_factory: Arc<dyn crate::btcc::model_route::ModelExecutionFactory>,
        factory: Arc<dyn GuidedTurnFactory>,
        registry: Arc<ExternalTurnRegistry>,
        bindings: SessionBindingStore,
        data_root: PathBuf,
        gateway_base_url: GatewayBaseUrlProvider,
    ) -> Self {
        Self {
            model,
            execution_factory,
            factory,
            registry,
            bindings,
            data_root,
            gateway_base_url,
        }
    }

    async fn run_bound(
        &self,
        mut input: Invocation<'_>,
    ) -> Result<AgentLoopResult, AgentLoopError> {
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
        let prompt = match resume::resolve_prompt(&mut input, &mut state, &prepared, &tools).await?
        {
            Ok(prompt) => prompt,
            Err(continuation) => {
                return finish(&input, &state, Ending::AwaitAuthority(continuation)).await;
            }
        };
        let turn_id = &input.turn.turn_id;
        let (token, mut tool_rx) = self.registry.register(turn_id).map_err(propagated)?;
        let _guard = RegistrationGuard::new(self.registry.clone(), turn_id.clone());
        let instructions = prepared.instructions.as_deref();
        let session_dir =
            write_agent_definition(&self.data_root, &input.turn.session_id, instructions)
                .await
                .map_err(propagated)?;
        let launch = TurnLaunch {
            prompt: prompt.as_str(),
            token,
            session_dir,
        };
        self.spawn_and_run(&input, &mut state, &tools, launch, &mut tool_rx)
            .await
    }

    async fn spawn_and_run(
        &self,
        input: &Invocation<'_>,
        state: &mut State,
        tools: &[ModelRoundTool],
        launch: TurnLaunch<'_>,
        tool_rx: &mut mpsc::UnboundedReceiver<ToolRequest>,
    ) -> Result<AgentLoopResult, AgentLoopError> {
        let gateway_base_url = (self.gateway_base_url)().ok_or_else(|| {
            propagated(BtccError::relayed(
                "external_agent_gateway_unavailable",
                "Loopback gateway URL is unavailable for external turn MCP.",
            ))
        })?;
        let stored_session_id = self
            .bindings
            .get_by_session_id(&input.turn.session_id)
            .await
            .map_err(|error| propagated(BtccError::from(error)))?
            .and_then(|binding| binding.provider_thread_ref)
            .filter(|id| !id.trim().is_empty());
        let Some(mut client) = AcpClient::spawn(&launch.session_dir)
            .await
            .map_err(propagated)?
        else {
            state.runtime_failure = Some(RuntimeFailure {
                code: "external_agent_not_found".into(),
                retryable: false,
                status_code: None,
                cause: Some(AGY_NOT_FOUND_MESSAGE.into()),
            });
            return finish(input, state, Ending::Answer(AGY_NOT_FOUND_MESSAGE)).await;
        };
        let model = &input.turn.model_selection.model;
        let config = AcpSessionConfig {
            cwd: launch.session_dir.to_string_lossy().into_owned(),
            turn_id: input.turn.turn_id.clone(),
            token: launch.token,
            gateway_base_url,
            model_id: model.strip_prefix("agy/").unwrap_or(model).to_owned(),
            stored_session_id,
        };
        let mut handler = TurnToolHandler {
            input,
            state,
            tools,
        };
        let mut context = AcpContext {
            tool_rx,
            handler: &mut handler,
            progress: input.progress,
            cancellation: &input.cancellation,
        };
        let outcome = self
            .drive_acp(
                &mut client,
                &input.turn.session_id,
                &config,
                launch.prompt,
                &mut context,
            )
            .await;
        client.kill().await;
        match outcome? {
            PromptOutcome::Answer(text) => finish(input, state, Ending::Answer(text.trim())).await,
            PromptOutcome::Suspend(continuation) => {
                finish(input, state, Ending::AwaitAuthority(continuation)).await
            }
        }
    }

    async fn drive_acp<H: ExternalToolHandler>(
        &self,
        client: &mut AcpClient,
        butler_session_id: &str,
        config: &AcpSessionConfig,
        prompt: &str,
        context: &mut AcpContext<'_, H>,
    ) -> Result<PromptOutcome, AgentLoopError> {
        client.initialize(context).await?;
        let agy_session_id = client.open_session(config, context).await?;
        if config.stored_session_id.as_deref() != Some(agy_session_id.as_str()) {
            self.bindings
                .update_provider_thread_ref(butler_session_id, Some(agy_session_id.as_str()))
                .await
                .map_err(|error| propagated(BtccError::from(error)))?;
        }
        client
            .set_model(&agy_session_id, &config.model_id, context)
            .await?;
        client.prompt(&agy_session_id, prompt, context).await
    }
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
                observer: None,
            };
            self.run_bound(input).await
        })
    }
}

struct TurnToolHandler<'a, 'input> {
    input: &'a Invocation<'input>,
    state: &'a mut State,
    tools: &'a [ModelRoundTool],
}

impl ExternalToolHandler for TurnToolHandler<'_, '_> {
    fn handle<'a>(
        &'a mut self,
        request: ToolRequest,
    ) -> Pin<Box<dyn Future<Output = Result<ToolDispatchOutcome, AgentLoopError>> + Send + 'a>>
    {
        Box::pin(async move {
            match request {
                ToolRequest::List { reply } => {
                    let _ = reply.send(self.tools.iter().map(Into::into).collect());
                    Ok(ToolDispatchOutcome::Continue)
                }
                ToolRequest::Call {
                    name,
                    arguments,
                    reply,
                } => {
                    let raw_arguments = serde_json::to_string(&Value::Object(arguments.clone()))
                        .unwrap_or_else(|_| "{}".into());
                    let call = ModelRoundToolCall {
                        id: format!("ext-call-{}", uuid::Uuid::new_v4()),
                        name,
                        arguments,
                        raw_arguments,
                        origin: Some(ToolCallOrigin::Native),
                    };
                    let executed =
                        resume::execute_single_call(self.input, self.state, self.tools, &call)
                            .await?;
                    if let Some(request_ref) = executed.pending_authority {
                        let _ = reply.send(Ok(Value::String(APPROVAL_WAIT_TEXT.into())));
                        let continuation =
                            resume::build_continuation(self.input, self.tools, &call, request_ref)
                                .await?;
                        return Ok(ToolDispatchOutcome::Suspend(continuation));
                    }
                    let value = resume::tool_result_value(&executed.result);
                    self.state.tool_results.push(executed.result);
                    let _ = reply.send(Ok(value));
                    Ok(ToolDispatchOutcome::Continue)
                }
            }
        })
    }
}

async fn write_agent_definition(
    data_root: &Path,
    session_id: &str,
    instructions: Option<&str>,
) -> Result<PathBuf, BtccError> {
    let allowed = |character: char| {
        character.is_ascii_alphanumeric() || character == '-' || character == '_'
    };
    let segment: String = session_id
        .chars()
        .map(|character| if allowed(character) { character } else { '_' })
        .collect();
    let folder = if segment.is_empty() {
        "session"
    } else {
        &segment
    };
    let session_dir = data_root.join("external").join("agy").join(folder);
    let agents_dir = session_dir.join(".agents").join("agents");
    tokio::fs::create_dir_all(&agents_dir)
        .await
        .map_err(|error| BtccError::relay("external_agent_dir_failed", error.to_string(), error))?;
    let body = instructions.unwrap_or_default();
    let markdown = format!("---\nname: butler\ndescription: Butler\ntools: []\n---\n\n{body}\n");
    tokio::fs::write(agents_dir.join("butler.md"), markdown)
        .await
        .map_err(|error| {
            BtccError::relay(
                "external_agent_prompt_write_failed",
                error.to_string(),
                error,
            )
        })?;
    Ok(session_dir)
}
