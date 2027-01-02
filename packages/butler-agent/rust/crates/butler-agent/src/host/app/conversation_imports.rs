use std::sync::Arc;

use butler_gateway::gateway::{AppConversationImports, ApplicationFuture, GatewayApplicationError};
use butler_turn::conversation::{AgentConversationStore, OutsideTurn};

pub(super) struct ConversationImports(pub(super) Arc<AgentConversationStore>);

impl AppConversationImports for ConversationImports {
    fn write(&self, session_hint: String, batch: Vec<OutsideTurn>) -> ApplicationFuture<()> {
        let store = self.0.clone();
        Box::pin(async move {
            store
                .import_outside_turns(session_hint, batch)
                .await
                .map_err(GatewayApplicationError::internal_from)
        })
    }
}
