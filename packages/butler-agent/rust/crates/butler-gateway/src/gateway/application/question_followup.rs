//! Later answers enter the existing authenticated message queue with a stable id.
use super::sessions::cleanup;
use super::{AppApplication, GatewayApplicationError};
use crate::gateway::InputOrigin;
use crate::gateway::{GatewayApplication, MessageSendRequest, SendMessageCommand};
use serde_json::json;

/// Later answers are queued under this client id prefix followed by the request ref.
pub(super) const CLIENT_ID_PREFIX: &str = "question-followup-";

pub(super) async fn send(
    app: &AppApplication,
    session: &str,
    request_ref: &str,
    input: &str,
    origin: InputOrigin,
) -> Result<(), GatewayApplicationError> {
    app.send_message(SendMessageCommand {
        origin,
        chat_id: session.into(),
        request: MessageSendRequest {
            image_edit: None,
            expected_project_id: None,
            content_parts: None,
            chat_id: Some(json!(session)),
            text: Some(json!(format!(
                "Answers to your deferred questions:\n{input}"
            ))),
            client_message_id: Some(json!(format!("{CLIENT_ID_PREFIX}{request_ref}"))),
            attachments: None,
            model: None,
            reasoning_effort: None,
            access_mode: None,
            plan_mode: None,
            subsession_result: None,
            schedule_run: None,
        },
    })
    .await?;
    app.dependencies
        .authority_handoff
        .settle_question_followup(request_ref.into())
        .await?;
    Ok(())
}

impl AppApplication {
    pub(super) fn authority_decide_future(
        &self,
        input: super::AppAuthorityDecisionInput,
    ) -> super::ApplicationFuture<super::AppAuthorityDecision> {
        let app = self.clone_handle();
        Box::pin(async move { app.authority_decide_owned(input).await })
    }

    pub(super) async fn authority_decide_owned(
        &self,
        input: super::AppAuthorityDecisionInput,
    ) -> Result<super::AppAuthorityDecision, GatewayApplicationError> {
        let timing = crate::gateway::command_timing::CommandTiming::new("approval_decision");
        let question = input.action == "answer";
        let session = self.owner_chat(input.owner_session_id.clone()).await?;
        timing.mark("owner_resolved");
        // No approval of a removed conversation can be decided, also one raised by
        // work that outlived the archive or a deletion still being cleaned up.
        if cleanup::deletion_pending(self, input.owner_session_id.clone()).await? {
            self.dependencies
                .authority_handoff
                .close_self_session(
                    input.owner_session_id.clone(),
                    "session_permanently_deleted".into(),
                )
                .await?;
        }
        if cleanup::chat_archived(self, session.clone()).await? {
            let hint = self.runtime_hint(&session).await?;
            self.dependencies
                .authority_handoff
                .close_self_session(hint, "session_archived".into())
                .await?;
        } else {
            cleanup::complete_archive(self, session.clone()).await?;
        }
        let mode = if matches!(input.action.as_str(), "allow" | "deny") {
            let controls = self
                .get_session_controls_view_owned(session.clone())
                .await?;
            Some(
                butler_turn::btcc::AccessMode::parse(&controls.controls.access_mode)
                    .ok_or_else(GatewayApplicationError::internal)?,
            )
        } else {
            None
        };
        let result = self
            .dependencies
            .authority_handoff
            .decide_with_access(input, mode)
            .await?;
        timing.mark("handoff_done");
        if let Some(followup) = &result.question_followup {
            super::question_followup::send(
                self,
                &session,
                &result.request_ref,
                followup,
                InputOrigin::User,
            )
            .await?;
        }
        if question {
            self.publish_gateway_event(
                "question.answered",
                serde_json::json!({"session_id":session,"request_ref":result.request_ref})
                    .as_object()
                    .cloned()
                    .ok_or_else(GatewayApplicationError::internal)?,
            )
            .await?;
        }
        Ok(result)
    }
}
