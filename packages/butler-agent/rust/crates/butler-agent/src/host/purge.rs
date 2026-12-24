//! The stores outside the App database that a permanently deleted chat leaves
//! data in: conversation store, turn store, session bindings, files, and what
//! memory, the profile and feedback learned from it alone.
mod files;

use std::{collections::BTreeSet, path::PathBuf, sync::Arc};

use butler_gateway::gateway::{
    AppConversationPurge, AppPurgeKeys, ApplicationFuture, GatewayApplicationError,
};
use butler_memory::cognition::{RememberedRuleOwner, purge_conversations};
use butler_memory::profile::ProfileService;
use butler_turn::btcc::SqlitePurgeRepository;
use butler_turn::conversation::AgentConversationStore;
use butler_turn::workspace::SessionBindingStore;
use tokio_util::sync::CancellationToken;

use super::guided::work_streams::WorkStreams;
use super::memory_jobs::continuity::Continuity;
use super::memory_jobs::daily::DailyCognitionJobs;

#[derive(Clone)]
pub(super) struct ConversationPurge {
    pub turns: Arc<SqlitePurgeRepository>,
    pub conversations: Arc<AgentConversationStore>,
    pub bindings: SessionBindingStore,
    pub work_streams: Arc<WorkStreams>,
    pub data_root: PathBuf,
    pub rules: Arc<RememberedRuleOwner>,
    pub daily: Arc<DailyCognitionJobs>,
    pub profile: Arc<ProfileService>,
    pub continuity: Arc<Continuity>,
    /// Cancelled at shutdown; ends the waits for memory write leases.
    pub stop: CancellationToken,
}

impl AppConversationPurge for ConversationPurge {
    fn capture(&self, session: String) -> ApplicationFuture<AppPurgeKeys> {
        let this = self.clone();
        Box::pin(async move { this.read_keys(session).await })
    }

    fn purge(&self, keys: AppPurgeKeys) -> ApplicationFuture<bool> {
        let this = self.clone();
        Box::pin(async move { this.remove(keys).await })
    }

    fn empty_logs(&self) -> ApplicationFuture<()> {
        let this = self.clone();
        Box::pin(async move {
            this.conversations
                .empty_wal()
                .await
                .map_err(GatewayApplicationError::internal_from)?;
            this.turns
                .empty_wal()
                .await
                .map_err(GatewayApplicationError::internal_from)
        })
    }
}

impl ConversationPurge {
    async fn read_keys(&self, session: String) -> Result<AppPurgeKeys, GatewayApplicationError> {
        let turns = self
            .turns
            .capture(session)
            .await
            .map_err(GatewayApplicationError::internal_from)?;
        let conversations = self
            .conversations
            .purge_keys(turns.sessions.iter().cloned().collect())
            .await
            .map_err(GatewayApplicationError::internal_from)?;
        let mut keys = AppPurgeKeys {
            sessions: turns.sessions,
            turns: turns.turns,
            tool_outputs: turns.tool_outputs,
            ..AppPurgeKeys::default()
        };
        keys.conversations.extend(conversations.conversations);
        keys.messages.extend(conversations.messages);
        keys.turns.extend(conversations.turns);
        Ok(keys)
    }

    /// Stops at the first failure; a later attempt repeats every step.
    async fn remove(&self, keys: AppPurgeKeys) -> Result<bool, GatewayApplicationError> {
        self.conversations
            .purge_conversations(
                keys.conversations.iter().cloned().collect(),
                keys.sessions.iter().cloned().collect(),
            )
            .await
            .map_err(GatewayApplicationError::internal_from)?;
        self.turns
            .purge(keys.sessions.clone(), keys.turns.clone())
            .await
            .map_err(GatewayApplicationError::internal_from)?;
        for session in &keys.sessions {
            self.bindings
                .delete_session(session)
                .await
                .map_err(GatewayApplicationError::internal_from)?;
        }
        self.work_streams
            .purge_sessions(keys.sessions.clone())
            .await
            .map_err(GatewayApplicationError::internal_from)?;
        let data_root = self.data_root.clone();
        let learned = (
            keys.sessions.clone(),
            keys.conversations.clone(),
            keys.messages.clone(),
        );
        tokio::task::spawn_blocking(move || files::remove(&data_root, &keys))
            .await
            .map_err(GatewayApplicationError::internal_from)?
            .map_err(GatewayApplicationError::internal_from)?;
        let (sessions, conversations, messages) = learned;
        let quoted = self
            .forget_learned(sessions, conversations, messages)
            .await?;
        // Last: what is stored from here on is built from the purged memory.
        let copies_in_use = self
            .turns
            .purge_working_copies()
            .await
            .map_err(GatewayApplicationError::internal_from)?;
        Ok(copies_in_use || quoted)
    }

    /// Rules, memory, profile, feedback and continuity, in that order. `true`
    /// when a running memory extraction still quotes the deleted chat.
    async fn forget_learned(
        &self,
        sessions: BTreeSet<String>,
        conversations: BTreeSet<String>,
        messages: BTreeSet<String>,
    ) -> Result<bool, GatewayApplicationError> {
        self.rules
            .purge_sessions(sessions, self.stop.child_token())
            .await
            .map_err(GatewayApplicationError::internal_from)?;
        let quoted = purge_conversations(
            &self.data_root,
            &self.daily.paths,
            self.daily.coordinator(),
            conversations.clone(),
            self.stop.child_token(),
        )
        .await
        .map_err(GatewayApplicationError::internal_from)?;
        self.profile
            .purge_messages(messages.clone())
            .await
            .map_err(GatewayApplicationError::internal_from)?;
        self.daily
            .feedback()
            .purge(messages)
            .await
            .map_err(GatewayApplicationError::internal_from)?;
        self.continuity
            .forget_conversations(conversations)
            .await
            .map_err(GatewayApplicationError::internal_from)?;
        Ok(quoted)
    }
}
