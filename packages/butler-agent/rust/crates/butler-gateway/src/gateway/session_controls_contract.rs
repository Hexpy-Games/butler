//! Session execution controls and plan proposals.
use super::*;
use serde::Deserialize;

/// The model of a turn the client starts without writing a message; what is absent follows the chat.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct TurnModel {
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
}

pub trait GatewaySessionControls: Send + Sync {
    /// The registered computer a conversation runs on (`chats.computer_id`).
    fn session_computer(&self, _session_id: String) -> ApplicationFuture<Option<String>> {
        Box::pin(async { Ok(None) })
    }

    fn project_transferred(
        &self,
        _chat_id: String,
        _turns: Vec<crate::gateway::RemovedComputerTurn>,
    ) -> ApplicationFuture<()> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }

    /// Main-only canonical download workspace.
    fn browser_download_context(
        &self,
        _session_id: String,
    ) -> ApplicationFuture<serde_json::Value> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }

    fn get_session_controls_view(
        &self,
        session_id: String,
    ) -> ApplicationFuture<AppSessionControlsView>;
    fn update_session_controls_view(
        &self,
        session_id: String,
        update: AppSessionControlUpdate,
    ) -> ApplicationFuture<AppSessionControlsView>;
    fn accept_plan_proposal(
        &self,
        session_id: String,
        message_id: String,
        model: TurnModel,
    ) -> ApplicationFuture<AppPlanProposalAccept>;
    fn retry_turn_with_current_controls(
        &self,
        turn_id: String,
        model: TurnModel,
    ) -> ApplicationFuture<MessageSendResult>;
}
