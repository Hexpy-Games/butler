//! Runtime owner shutdown after admission has stopped and Turn futures have drained.

use super::*;
use crate::host::service::shutdown_trace::measure;
use butler_models::models::ModelProvider;
use butler_runtime::skills::Skills;

pub(super) struct RuntimeOwners {
    pub(super) stores: RuntimeStores,
    pub(super) project_work: Arc<ProjectWork>,
    pub(super) project_tools: Arc<crate::host::guided::project_tools::GuidedProjectTools>,
    pub(super) session_worktrees: SessionWorktrees,
    pub(super) image_files: Arc<butler_gateway::gateway::AppImageFiles>,
    pub(super) attachment_context: Arc<butler_runtime::context::AttachmentContext>,
    pub(super) memory_sync: crate::host::memory_jobs::sync::MemorySync,
    pub(super) embedding: Arc<super::super::EmbeddingOwner>,
    pub(super) profile: Arc<ProfileService>,
    pub(super) cognition: Arc<CognitionPromptReader>,
    pub(super) memory_query: Arc<ExactMemoryQuery>,
    pub(super) memory_recall: Arc<MemoryRecall>,
    pub(super) conversation_reference: Arc<ConversationSessionReference>,
    pub(super) conversation_tools: Arc<ConversationTools>,
    pub(super) observer: Arc<ConversationObserver>,
    pub(super) project_ledger: ProjectLedger,
    pub(super) command: Arc<crate::host::guided::command::GuidedCommand>,
    pub(super) commands: Commands,
    pub(super) tool_output: ToolOutput,
    pub(super) context_maintenance: Arc<ContextMaintenance>,
    pub(super) files: WorkspaceFiles,
    pub(super) mutations: WorkspaceMutations,
    pub(super) work_streams: Arc<super::super::WorkStreams>,
    pub(super) skills: Arc<Skills>,
    pub(super) provider: Arc<ModelProvider>,
}

impl HostDependencies for RuntimeOwners {
    fn close(&self) -> PortFuture<'_, ()> {
        Box::pin(async move {
            measure("runtime_one_shot", self.provider.close()).await;
            measure(
                "runtime_context_maintenance",
                self.context_maintenance.close(),
            )
            .await;
            butler_platform::system_wake::close().await;
            measure("runtime_project_tools", self.project_tools.close()).await;
            measure("runtime_project_work", self.project_work.close()).await;
            measure("runtime_session_worktrees", self.session_worktrees.close()).await;
            let image_files = measure("runtime_image_files", self.image_files.close())
                .await
                .map_err(|source| {
                    BtccError::relayed("image_files_close_failed", "Image file owner did not close")
                        .with_source(source)
                });
            let attachment_context = measure(
                "runtime_attachment_context",
                self.attachment_context.close(),
            )
            .await
            .map_err(setup);
            let memory_sync = measure("runtime_memory_sync", self.memory_sync.close()).await;
            let embedding = measure("runtime_embedding", self.embedding.close())
                .await
                .map_err(setup);
            measure("runtime_profile", self.profile.close()).await;
            measure("runtime_cognition", self.cognition.close()).await;
            measure("runtime_memory_recall", self.memory_recall.close()).await;
            let conversation_tools = measure(
                "runtime_conversation_tools",
                self.conversation_tools.close(),
            )
            .await
            .map_err(setup);
            let memory_query = measure("runtime_memory_query", self.memory_query.close())
                .await
                .map_err(|e| BtccError::relayed(e.code(), e.message()));
            let conversation_reference = measure(
                "runtime_conversation_reference",
                self.conversation_reference.close(),
            )
            .await
            .map_err(|e| BtccError::relayed(e.code(), e.message()));
            measure("runtime_project_ledger", self.project_ledger.close()).await;
            measure("runtime_command", self.command.close()).await;
            measure("runtime_commands", self.commands.close()).await;
            measure("runtime_tool_output", self.tool_output.close()).await;
            measure("runtime_files", self.files.close()).await;
            measure("runtime_mutations", self.mutations.close()).await;
            measure("runtime_skills", self.skills.close()).await;
            let work_streams = measure("runtime_work_streams", self.work_streams.close()).await;
            let observer = self.close_observers().await;
            let stores = measure("runtime_stores", self.stores.close()).await;
            image_files
                .and(attachment_context)
                .and(memory_sync)
                .and(conversation_tools)
                .and(memory_query)
                .and(conversation_reference)
                .and(observer)
                .and(work_streams)
                .and(stores)
                .and(embedding)
        })
    }
}

/// The conversation memory readers. Exact source readers share a path
/// authority and a bounded blocking pool. A turn's tools read through them,
/// and the main answers a registered computer's reads with the same ones.
#[derive(Clone)]
pub(crate) struct MemoryReads {
    pub(crate) query: Arc<ExactMemoryQuery>,
    pub(crate) recall: Arc<MemoryRecall>,
    pub(crate) reference: Arc<ConversationSessionReference>,
    pub(crate) tools: Arc<ConversationTools>,
}

pub(super) fn memory_reads(
    data_root: &std::path::Path,
    paths: &butler_memory::cognition::CognitionPathEnvironment,
    recall: Arc<MemoryRecall>,
    conversation: &butler_runtime::context::ContextConversation,
) -> MemoryReads {
    let sources = Arc::new(crate::host::MemorySourceReader::new(
        data_root.to_owned(),
        paths.clone(),
    ));
    MemoryReads {
        query: Arc::new(ExactMemoryQuery::new(data_root, 2)),
        recall,
        reference: Arc::new(ConversationSessionReference::new(data_root, 2, sources)),
        tools: Arc::new(ConversationTools::new(
            data_root.to_owned(),
            Arc::new(conversation.clone()),
            2,
        )),
    }
}

pub(super) fn workspace_services(
    stores: &RuntimeStores,
    commands: &Commands,
    files: &WorkspaceFiles,
    host_environment: &Arc<std::collections::HashMap<String, String>>,
    paths: &RuntimePaths,
) -> (SessionWorktrees, SessionWorkspaceRecovery) {
    let session_worktrees = SessionWorktrees::new(
        stores.bindings.clone(),
        commands.clone(),
        files.clone(),
        host_environment.clone(),
        paths.data_root.clone(),
        Arc::new(SystemIdentity),
    );
    let workspace_recovery = SessionWorkspaceRecovery::new(
        stores.bindings.clone(),
        commands.clone(),
        files.clone(),
        host_environment.clone(),
        paths.data_root.clone(),
    );
    (session_worktrees, workspace_recovery)
}

impl RuntimeOwners {
    async fn close_observers(&self) -> Result<(), BtccError> {
        measure("runtime_observer", self.observer.close())
            .await
            .map_err(BtccError::from)
    }
}

/// Dependencies passed into the external (`agy`) agent loop alongside the native loop.
pub(super) struct ExternalLoopDeps {
    pub(super) external_turns: Arc<btcc::ExternalTurnRegistry>,
    pub(super) bindings: butler_turn::workspace::SessionBindingStore,
    pub(super) data_root: PathBuf,
    pub(super) app_endpoint: Arc<crate::host::ActiveAppEndpoint>,
}

impl ExternalLoopDeps {
    /// Create the process-wide external turn registry with the loop's other dependencies.
    pub(super) fn new(
        bindings: &butler_turn::workspace::SessionBindingStore,
        data_root: &std::path::Path,
        app_endpoint: Arc<crate::host::ActiveAppEndpoint>,
    ) -> Self {
        Self {
            external_turns: Arc::new(btcc::ExternalTurnRegistry::new()),
            bindings: bindings.clone(),
            data_root: data_root.to_path_buf(),
            app_endpoint,
        }
    }
}

/// Compose the process loop and its durable model-route retry owner together.
pub(super) fn agent_loop(
    models: &super::super::ProcessModels,
    repositories: &Arc<BtccRepositories>,
    factory: GuidedTurnFactoryAdapter,
    retry_base_ms: f64,
    external_deps: ExternalLoopDeps,
) -> Arc<dyn btcc::AgentLoop> {
    let ExternalLoopDeps {
        external_turns,
        bindings,
        data_root,
        app_endpoint,
    } = external_deps;
    let execution_factory: Arc<dyn btcc::model_route::ModelExecutionFactory> =
        Arc::new(TurnModelExecutionFactory::new(
            repositories.clone(),
            ModelRouteRetryConfig::new(retry_base_ms),
        ));
    let factory: Arc<dyn btcc::GuidedTurnFactory> = Arc::new(factory);
    let native: Arc<dyn btcc::AgentLoop> = Arc::new(ProductionAgentLoop::native(
        models.provider.clone(),
        execution_factory.clone(),
        factory.clone(),
        None,
    ));
    let gateway_base_url: btcc::GatewayBaseUrlProvider =
        Arc::new(move || app_endpoint.snapshot().and_then(|active| active.base_url));
    let external: Arc<dyn btcc::AgentLoop> = Arc::new(btcc::ExternalAgentLoop::new(
        models.provider.clone(),
        execution_factory,
        factory,
        external_turns,
        bindings,
        repositories.clone(),
        data_root,
        gateway_base_url,
        models.one_shot.clone(),
    ));
    Arc::new(super::agent_loop_select::SelectingAgentLoop { native, external })
}
