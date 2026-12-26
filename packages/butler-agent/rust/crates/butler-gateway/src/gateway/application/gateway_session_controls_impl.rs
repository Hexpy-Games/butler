use super::*;

impl crate::gateway::GatewaySessionControls for AppApplication {
    fn session_computer(&self, session_id: String) -> ApplicationFuture<Option<String>> {
        let this = self.clone_handle();
        Box::pin(async move { this.session_computer_owned(session_id).await })
    }

    fn project_transferred(
        &self,
        chat_id: String,
        turns: Vec<crate::gateway::RemovedComputerTurn>,
    ) -> ApplicationFuture<()> {
        let this = self.clone_handle();
        Box::pin(async move { this.project_transferred(chat_id, turns).await })
    }

    fn browser_download_context(&self, session_id: String) -> ApplicationFuture<Value> {
        let this = self.clone_handle();
        Box::pin(async move { this.browser_download_context_owned(session_id).await })
    }

    fn get_session_controls_view(
        &self,
        session_id: String,
    ) -> ApplicationFuture<AppSessionControlsView> {
        let this = self.clone_handle();
        Box::pin(async move { this.get_session_controls_view_owned(session_id).await })
    }
    fn update_session_controls_view(
        &self,
        session_id: String,
        update: AppSessionControlUpdate,
    ) -> ApplicationFuture<AppSessionControlsView> {
        let this = self.clone_handle();
        Box::pin(async move {
            this.update_session_controls_view_owned(session_id, update)
                .await
        })
    }
    fn accept_plan_proposal(
        &self,
        session_id: String,
        message_id: String,
        model: TurnModel,
    ) -> ApplicationFuture<AppPlanProposalAccept> {
        let this = self.clone_handle();
        Box::pin(async move {
            this.accept_plan_proposal_owned(session_id, message_id, model)
                .await
        })
    }
    fn retry_turn_with_current_controls(
        &self,
        turn_id: String,
        model: TurnModel,
    ) -> ApplicationFuture<MessageSendResult> {
        let this = self.clone_handle();
        Box::pin(async move {
            this.retry_turn_with_current_controls_owned(turn_id, model)
                .await
        })
    }
}
