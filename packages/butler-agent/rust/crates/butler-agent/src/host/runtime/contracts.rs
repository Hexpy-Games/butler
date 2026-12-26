use std::{path::PathBuf, sync::Arc};

use crate::host::memory_jobs::context_maintenance::ContextMaintenance;
use butler_core::locale::LocaleCollation;
use butler_ledger::project_ledger::ProjectLedger;
use butler_runtime::context::ContextBudgetOwner;
use butler_runtime::skills::Skills;
use butler_turn::btcc::{
    Btcc, BtccError, BtccHost, ContextCompactionRepository, PrincipalAuthority,
    SessionWorkRepository, StorageProgressPublication,
};
use butler_turn::conversation::AgentConversationStore;
use butler_turn::workspace::{SessionBindingStore, SessionWorkspaceRecovery, SessionWorktrees};

use super::super::{ProcessModels, WorkStreams};

pub(crate) struct RuntimePaths {
    pub data_root: PathBuf,
    pub requested_data_root: PathBuf,
    pub installation_root: PathBuf,
    pub executable_path: PathBuf,
    pub resource_root: PathBuf,
    pub workspace_root: PathBuf,
    pub unclean_previous_exit: bool,
}

/// Ingress holds this owner, admits via BTCC, then awaits close before process exit.
pub(crate) struct AgentRuntime {
    pub plugins: Arc<crate::host::plugins::Plugins>,
    pub hooks: Arc<dyn butler_core::hooks::HookPort>,
    pub data_reset: Arc<crate::host::service::data_reset::Control>,
    pub memory_acquisition: Arc<crate::host::embedding::worker::assets::Acquisition>,
    pub service_shutdown: tokio_util::sync::CancellationToken,
    pub btcc: Btcc,
    pub canon: Arc<crate::host::app::canon::AppCanon>,
    pub bindings: SessionBindingStore,
    pub turn_purge: Arc<butler_turn::btcc::SqlitePurgeRepository>,
    pub models: ProcessModels,
    pub context_budget: Arc<ContextBudgetOwner>,
    pub continuity: Arc<crate::host::memory_jobs::continuity::Continuity>,
    pub context_compactions: ContextCompactionRepository,
    pub collation: Arc<LocaleCollation>,
    pub progress: StorageProgressPublication,
    pub thinking: butler_turn::btcc::AnswerDraftPublisher,
    pub answer_drafts: butler_turn::btcc::AnswerDraftPublisher,
    pub conversations: Arc<AgentConversationStore>,
    pub conversation_observer: Arc<crate::host::ConversationObserver>,
    pub image_files: Arc<butler_gateway::gateway::AppImageFiles>,
    pub authority: Arc<PrincipalAuthority>,
    pub project_ledger: ProjectLedger,
    pub session_work: Arc<SessionWorkRepository>,
    pub session_worktrees: SessionWorktrees,
    pub workspace_recovery: SessionWorkspaceRecovery,
    pub inbound_queue: Arc<butler_gateway::gateway::InboundQueue>,
    pub restart_tool_journal: Arc<butler_turn::btcc::ToolJournalRepository>,
    pub restart_effect_journal: Arc<butler_turn::btcc::StorageEffectJournal>,
    pub usage_lineage: Arc<butler_runtime::operations::UsageLineage>,
    pub subsessions: Arc<butler_turn::btcc::SubsessionService>,
    pub external_turns: Arc<butler_turn::btcc::ExternalTurnRegistry>,
    pub work_streams: Arc<WorkStreams>,
    pub skills: Arc<Skills>,
    pub mcp_client: Arc<butler_models::mcp_client::McpClient>,
    pub(in crate::host) daily_cognition: Arc<crate::host::memory_jobs::daily::DailyCognitionJobs>,
    pub context_maintenance: Arc<ContextMaintenance>,
    pub memory_writes: Arc<butler_memory::cognition::RememberedRuleOwner>,
    pub memory_management: Arc<butler_memory::management::MemoryManagement>,
    pub profile: Arc<butler_memory::profile::ProfileService>,
    /// Conversation memory readers; the main also answers a computer's reads with them.
    pub memory_reads: super::MemoryReads,
    pub(super) host: BtccHost,
}

impl AgentRuntime {
    pub(crate) async fn close(&self) -> Result<(), BtccError> {
        crate::host::service::shutdown_trace::measure(
            "embedding_acquisition",
            self.memory_acquisition.close(),
        )
        .await;
        self.host.close().await
    }
}
