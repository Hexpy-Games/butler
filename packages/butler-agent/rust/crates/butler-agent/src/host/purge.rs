//! The stores outside the App database that a permanently deleted chat leaves
//! data in: conversation store, turn store, session bindings and files.
mod files;

use std::{path::PathBuf, sync::Arc};

use butler_gateway::gateway::{
    AppConversationPurge, AppPurgeKeys, ApplicationFuture, GatewayApplicationError,
};
use butler_turn::btcc::SqlitePurgeRepository;
use butler_turn::conversation::AgentConversationStore;
use butler_turn::workspace::SessionBindingStore;

#[derive(Clone)]
pub(super) struct ConversationPurge {
    pub turns: Arc<SqlitePurgeRepository>,
    pub conversations: Arc<AgentConversationStore>,
    pub bindings: SessionBindingStore,
    pub data_root: PathBuf,
}

impl AppConversationPurge for ConversationPurge {
    fn capture(&self, session: String) -> ApplicationFuture<AppPurgeKeys> {
        let this = self.clone();
        Box::pin(async move { this.read_keys(session).await })
    }

    fn purge(&self, keys: AppPurgeKeys) -> ApplicationFuture<()> {
        let this = self.clone();
        Box::pin(async move { this.remove(keys).await })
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
    async fn remove(&self, keys: AppPurgeKeys) -> Result<(), GatewayApplicationError> {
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
        let data_root = self.data_root.clone();
        tokio::task::spawn_blocking(move || files::remove(&data_root, &keys))
            .await
            .map_err(GatewayApplicationError::internal_from)?
            .map_err(GatewayApplicationError::internal_from)
    }
}
