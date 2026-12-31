//! Concrete per-execution composition over the retained native domain owners.

mod authority;
mod hooks;
mod prompt_state;
pub(super) mod surface;
mod tool_binding;
mod workspace;

use self::authority::BoundAuthority;
use std::path::PathBuf;
use std::sync::Arc;

use butler_memory::cognition::{ExactMemoryQuery, MemoryRecall};
use butler_runtime::capabilities::Capabilities;
use butler_runtime::context::ConversationSessionReference;
use butler_turn::btcc::{
    AgentLoopProgress, BoundGuidedTurn, BtccError, BtccRepositories, ContextCompactionRepository,
    EffectJournal, GuidedPolicyDependencies, GuidedTurnFactory, GuidedTurnInputs, GuidedTurnStart,
    ModelRoundPort, PortFuture,
};
use butler_turn::conversation::CanonicalMemoryReadBinding;

use crate::host::{
    GuidedActivity, GuidedJournal, GuidedPreparation, GuidedTools, GuidedWorkAdapter,
    GuidedWorkTools, PreparedNativeGuidedTurn,
    resolve_guided_response_language,
};

/// All fields are process services or immutable host configuration, never Turn state.
pub(crate) struct GuidedTurnFactoryAdapter {
    pub hooks: Option<Arc<dyn butler_core::hooks::HookPort>>,
    pub preparation: GuidedPreparation,
    pub documents: BtccRepositories,
    pub effects: Arc<dyn EffectJournal>,
    pub capabilities: Arc<Capabilities>,
    pub command: Arc<crate::host::guided::command::GuidedCommand>,
    pub project_tools: Arc<crate::host::guided::project_tools::GuidedProjectTools>,
    pub tool_artifacts: Arc<crate::host::ToolArtifactReader>,
    pub memory_query: Arc<ExactMemoryQuery>,
    pub memory_recall: Arc<MemoryRecall>,
    pub memory_writes: super::tools::MemoryWriteServices,
    pub conversation_reference: Arc<ConversationSessionReference>,
    pub conversation_tools: Arc<butler_runtime::context::ConversationTools>,
    pub compactions: ContextCompactionRepository,
    pub attachment_context: Arc<butler_runtime::context::AttachmentContext>,
    pub verified_image_payload: Arc<dyn butler_turn::btcc::VerifiedImagePayloadPort>,
    pub butler_data: PathBuf,
    pub installation_root: PathBuf,
    pub protected_ledger_roots: Vec<PathBuf>,
    pub subsessions: Arc<butler_turn::btcc::SubsessionService>,
    pub work_streams: Arc<crate::host::WorkStreams>,
    pub mcp_client: Arc<butler_models::mcp_client::McpClient>,
    pub profile: Arc<butler_memory::profile::ProfileService>,
    pub monitoring: Arc<crate::host::MonitoringReaders>,
    pub session_worktrees: butler_turn::workspace::SessionWorktrees,
    pub web_access: Arc<butler_runtime::web_access::WebAccess>,
    pub app_endpoint: Arc<crate::host::ActiveAppEndpoint>,
}

struct BoundTurn<'a> {
    inputs: Option<GuidedTurnInputs>,
    _stages: butler_platform::secure_fs::StageScope,
    _root_pins: Vec<Arc<butler_platform::secure_fs::RootPin>>,
    progress: &'a dyn AgentLoopProgress,
    base: &'a dyn ModelRoundPort,
}

impl GuidedTurnFactoryAdapter {
    /// The turn's journal, once the calls it already holds have set their
    /// marks on `tools`.
    async fn journal(
        &self,
        turn: &butler_turn::btcc::TurnRecord,
        activity: &Arc<GuidedActivity>,
        tools: &Arc<GuidedTools>,
    ) -> Result<Arc<GuidedJournal>, BtccError> {
        tools.restore_marks().await?;
        Ok(Arc::new(GuidedJournal::new(
            turn.turn_id.clone(),
            self.preparation.journal.clone(),
            activity.clone(),
            self.subsessions.repository(),
            tools.clone(),
        )))
    }

    fn effect_service(&self) -> Arc<butler_turn::btcc::EffectService> {
        Arc::new(butler_turn::btcc::EffectService::new(
            self.effects.clone(),
            Arc::new(|| {
                butler_models::models::ModelConfigurationClock::now_iso(
                    &crate::host::SystemIdentity,
                )
            }),
        ))
    }

    async fn prepare(
        &self,
        start: &GuidedTurnStart<'_>,
    ) -> Result<PreparedNativeGuidedTurn, BtccError> {
        self.preparation
            .prepare(
                start,
                self.monitoring.browsing_agent_setting().await != "off",
            )
            .await
    }

    async fn permission_config(&self) -> super::tools::permission_surface::Config {
        super::tools::permission_surface::Config {
            phase_surface_flag: self.preparation.phase_surface_flag.clone(),
            operation_replay_flag: self.preparation.operation_replay_flag.clone(),
            default_workspace: self.preparation.default_workspace.clone(),
            browsing_agent: self.monitoring.browsing_agent_setting().await != "off",
        }
    }

    async fn skill_catalog(&self, project_id: Option<String>) -> Result<String, BtccError> {
        self.capabilities
            .compact_skill_catalog(project_id)
            .await
            .map_err(|cause| error(cause.code()))
    }
}

fn bound_project_id(project_id: Option<&str>, context: &serde_json::Value) -> Option<String> {
    project_id.map(str::to_owned).or_else(|| {
        context
            .get("projectRef")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    })
}

impl BoundGuidedTurn for BoundTurn<'_> {
    fn take_inputs(&mut self) -> Result<GuidedTurnInputs, BtccError> {
        self.inputs
            .take()
            .ok_or_else(|| error("guided_turn_already_taken"))
    }
    fn progress(&self) -> &dyn AgentLoopProgress {
        self.progress
    }
    fn base(&self) -> &dyn ModelRoundPort {
        self.base
    }
}

impl GuidedTurnFactoryAdapter {
    async fn tool_surface(
        &self,
        phase: &mut butler_turn::btcc::GuidedPhaseSelection,
    ) -> Result<Vec<butler_turn::btcc::ModelRoundTool>, BtccError> {
        surface::for_owner(
            phase,
            &self.subsessions,
            &self.monitoring,
            self.preparation.catalog.snapshot(),
        )
        .await
    }
}

impl GuidedTurnFactory for GuidedTurnFactoryAdapter {
    fn bind_pre_model<'a>(
        &'a self,
        start: GuidedTurnStart<'a>,
    ) -> PortFuture<'a, Box<dyn BoundGuidedTurn + 'a>> {
        Box::pin(async move {
            let mut prepared = self.prepare(&start).await?;
            let phase = &mut prepared.phase;
            let (workspace_path, root_pins, inventory) =
                self.resolved_workspace(&prepared.workspace, phase).await?;
            let workspace = workspace::recovered(&prepared.workspace, &workspace_path, inventory);
            let (surface, open_asks) = prompt_state::surface(self, start.turn, phase).await?;
            let phase = &prepared.phase;
            let policy = &phase.execution_policy;
            let language = resolve_guided_response_language(start.turn, &self.documents).await;
            let (work, work_tools) =
                self.work_adapters(start.turn, phase, &prepared.work_scope, language.clone())?;
            let activity = restore_activity(start.turn, &prepared)?;
            let hooks = self.hook_binding(start.turn, phase).await?.map(Arc::new);
            let turn_guard = self.guard(start.turn, &prepared.semantic, &policy.role).await?;
            let trusted_user_message = match turn_guard.ordered_by() {
                Some(words) => words.to_owned(),
                None => self.trusted_user_message(start.turn, &policy.role).await?,
            };
            let tools = self
                .bind_tools(tool_binding::Input {
                    turn: start.turn,
                    semantic: &prepared.semantic,
                    phase,
                    workspace,
                    workspace_path,
                    authority_owner: prepared.authority_owner,
                    open_asks: open_asks.clone(),
                    surface,
                    work_tools,
                    activity: activity.clone(),
                    hooks: hooks.clone(),
                    language: language.clone(),
                    turn_guard,
                    trusted_user_message,
                })
                .await?;
            let journal = self.journal(start.turn, &activity, &tools).await?;
            let (prompt, context) = prompt_state::ports(
                self,
                start.turn,
                prompt_state::Inputs {
                    open_asks,
                    phase: prepared.phase,
                    work: prepared.initial_work,
                    work_scope: prepared.work_scope,
                    response_language: language,
                    continuation_budget_enabled: prepared.budget.is_some(),
                },
            )
            .await?;
            let authority = Arc::new(BoundAuthority::new(start.turn.turn_id.clone(), activity));
            let stream_relay = super::tools::AnswerBlocksStream::relay(tools.clone());
            let inputs = GuidedTurnInputs {
                semantic: prepared.semantic,
                dependencies: GuidedPolicyDependencies {
                    hooks,
                    prompt,
                    authority,
                    context,
                    tools,
                    journal,
                    work,
                    verified_image_payload: Some(self.verified_image_payload.clone()),
                    stream_observer: Some(stream_relay.observer()),
                    identity_observer: None,
                },
                authority_decision: prepared.authority_decision,
                operation_results: prepared.operation_results,
                budget: prepared.budget,
                source_revision: prepared.source_revision,
                stream_relay: Some(stream_relay),
            };
            Ok(bound_turn(inputs, &start, root_pins, &self.butler_data))
        })
    }
}

/// The App's project source references of the turn (`projectSources`).
fn project_sources(context: &serde_json::Value) -> Vec<serde_json::Value> {
    context
        .get("projectSources")
        .and_then(serde_json::Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn error(code: &str) -> BtccError {
    BtccError::relayed(code.to_owned(), code)
}

/// The wire name of a reasoning effort.
fn reasoning_text(effort: &impl serde::Serialize) -> Result<String, BtccError> {
    serde_json::to_value(effort)
        .map_err(|source| error("invalid_reasoning_effort").with_source(source))?
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| error("invalid_reasoning_effort"))
}

impl GuidedTurnFactoryAdapter {
    // Both owners share the admitted tool grant; the model never authors that grant.
    fn work_adapters(
        &self,
        turn: &butler_turn::btcc::TurnRecord,
        phase: &butler_turn::btcc::GuidedPhaseSelection,
        scope: &butler_turn::btcc::WorkTurnScope,
        language: String,
    ) -> Result<(Arc<GuidedWorkAdapter>, GuidedWorkTools), BtccError> {
        let policy = &phase.execution_policy;
        let work = GuidedWorkAdapter::new(
            self.preparation.work.clone(),
            scope.clone(),
            policy.tracking_mode.clone(),
            self.preparation.subsessions.repository(),
            language,
            turn.original_message.clone(),
        )?
        .with_outside_request(turn.text_from_outside())
        .with_capability_recovery(phase, self.preparation.journal.clone());
        let tools = GuidedWorkTools::new(
            self.preparation.work.clone(),
            scope.clone(),
            self.documents.canon_storage(),
        )
        .with_child_tools(
            (policy.role.as_str() != "butler").then(|| phase.authorized_names.clone()),
        );
        Ok((Arc::new(work), tools))
    }
}

/// The project folder for containment: a moved folder counts when the user
/// consented to it; otherwise a project turn's folder does. The reference
/// keeps the decision so a folder switch can change it.
fn project_folder(
    workspace: &butler_turn::workspace::WorkspaceReference,
    phase: &butler_turn::btcc::GuidedPhaseSelection,
) -> Option<PathBuf> {
    let policy = &phase.execution_policy;
    let consented = workspace.consent().unwrap_or(policy.project_id.is_some());
    workspace.set_consent(consented);
    consented.then(|| PathBuf::from(&policy.workspace_path))
}

fn bound_turn<'a>(
    inputs: GuidedTurnInputs,
    start: &GuidedTurnStart<'a>,
    root_pins: Vec<Arc<butler_platform::secure_fs::RootPin>>,
    data: &std::path::Path,
) -> Box<dyn BoundGuidedTurn + 'a> {
    Box::new(BoundTurn {
        inputs: Some(inputs),
        _root_pins: root_pins,
        _stages: butler_platform::secure_fs::StageScope::new(
            data,
            &start.turn.turn_id,
            start
                .turn
                .context
                .pointer("/executionPolicy/subsession")
                .filter(|value| value.is_object())
                .map(|_| start.turn.session_id.clone()),
        ),
        progress: start.progress,
        base: start.base,
    })
}

fn app_session_id(context: &serde_json::Value) -> Option<String> {
    context
        .get("appSessionId")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
}

pub(super) fn plan_mode(
    turn: &butler_turn::btcc::TurnRecord,
    role: &butler_turn::btcc::PolicyRole,
) -> bool {
    *role == butler_turn::btcc::PolicyRole::Butler
        && turn.model_selection.controls.get("planMode") == Some(&serde_json::Value::Bool(true))
}

fn web_session(
    access: &butler_runtime::web_access::WebAccess,
    turn: &butler_turn::btcc::TurnRecord,
    phase: &butler_turn::btcc::GuidedPhaseSelection,
) -> butler_runtime::web_access::WebSession {
    let policy = &phase.execution_policy;
    access
        .session_for_turn(turn.original_message.clone())
        .with_usage(
            policy.usage_root(&turn.session_id).map(str::to_owned),
            policy.usage_role().into(),
        )
}

fn memory_binding(
    turn: &butler_turn::btcc::TurnRecord,
    phase: &butler_turn::btcc::GuidedPhaseSelection,
) -> CanonicalMemoryReadBinding {
    let policy = &phase.execution_policy;
    CanonicalMemoryReadBinding {
        runtime_session_id: turn.session_id.clone(),
        turn_id: turn.turn_id.clone(),
        project_id: bound_project_id(policy.project_id.as_deref(), &turn.context),
        usage_root: policy.usage_root(&turn.session_id).map(str::to_owned),
        usage_role: Some(policy.usage_role().into()),
        elsewhere: false,
    }
}

/// Creates the activity, restoring what a suspended execution had shown.
fn restore_activity(
    turn: &butler_turn::btcc::TurnRecord,
    prepared: &PreparedNativeGuidedTurn,
) -> Result<Arc<GuidedActivity>, BtccError> {
    let work = &prepared.initial_work;
    let activity = Arc::new(GuidedActivity::new(
        turn.turn_id.clone(),
        prepared.source_revision.clone(),
        work.context
            .as_ref()
            .filter(|_| work.bound)
            .map(|context| &context.work),
    ));
    if let Some(saved) = prepared
        .semantic
        .authority
        .as_ref()
        .and_then(|value| value.presentation.as_ref())
    {
        activity.restore(&saved.activity)?;
    }
    Ok(activity)
}
