//! Durable completion turns use the same queue and idempotency key as immediate results.
use super::{super::*, gate::Hold, outbox};
use crate::gateway::InputOrigin;
use crate::gateway::application::{sessions::identity::resolve_owner, storage::AppStorageCode};
use crate::gateway::{GatewayApplication, MessageSendRequest, SendMessageCommand};
use butler_turn::btcc::AccessMode;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

/// Quiet hours hold the results of scheduled and connector runs, not of a turn that only carries the outside-content mark.
fn bypasses_quiet_hours(run: Option<&butler_turn::btcc::ScheduleRunContext>) -> bool {
    run.is_none_or(|run| !run.unattended && run.automation_id.is_empty())
}

#[derive(serde::Serialize, serde::Deserialize)]
struct HeldResult {
    text: Option<Value>,
    client_message_id: Option<Value>,
    model: Option<Value>,
    reasoning_effort: Option<Value>,
    subsession_result: Option<butler_turn::btcc::SubsessionResultContext>,
    schedule_run: Option<butler_turn::btcc::ScheduleRunContext>,
}
impl From<MessageSendRequest> for HeldResult {
    fn from(r: MessageSendRequest) -> Self {
        Self {
            text: r.text,
            client_message_id: r.client_message_id,
            model: r.model,
            reasoning_effort: r.reasoning_effort,
            subsession_result: r.subsession_result,
            schedule_run: r.schedule_run,
        }
    }
}
impl From<HeldResult> for MessageSendRequest {
    fn from(r: HeldResult) -> Self {
        Self {
            text: r.text,
            client_message_id: r.client_message_id,
            model: r.model,
            reasoning_effort: r.reasoning_effort,
            subsession_result: r.subsession_result,
            schedule_run: r.schedule_run,
            ..Self::default()
        }
    }
}

impl AppApplication {
    pub(crate) async fn subsession_result_owned(
        &self,
        command: SendMessageCommand,
    ) -> Result<Value, GatewayApplicationError> {
        let mut command = command;
        command.request.schedule_run = command
            .request
            .schedule_run
            .filter(|r| r.unattended || r.connector_event);
        let bypass = bypasses_quiet_hours(command.request.schedule_run.as_ref());
        let context = command
            .request
            .subsession_result
            .as_ref()
            .ok_or_else(GatewayApplicationError::internal)?;
        let source = format!("work-result:{}:{}", context.relation_id, context.result_id);
        let title = context.safe_title.clone();
        let parent = context.parent_session_id.clone();
        let client = command
            .request
            .client_message_id
            .as_ref()
            .and_then(Value::as_str)
            .map(super::super::admission_identity::canonical_client_id);
        let payload = serde_json::to_value(HeldResult::from(command.request))
            .map_err(GatewayApplicationError::internal_from)?;
        let now = self.dependencies.identity_clock.now_iso();
        let id = format!(
            "work-result-{}",
            butler_turn::btcc::digest_identity(&source)
        );
        let key = id.clone();
        let chat = command.chat_id;
        let queued = json!({"chat_id": chat.clone(), "client_message_id": client});
        let retry_chat = chat.clone();
        let stored = self
            .hold_work_result(parent, [chat, key, source, title], payload, bypass, now)
            .await?;
        // The chat was deleted: the sender is answered for good, nothing is kept.
        if !stored {
            return Ok(json!({"state":"failed"}));
        }
        self.retry_model_results(retry_chat).await?;
        let result = self.deliver_work_result(id.clone()).await;
        if let Err(error) = &result {
            self.initiated_failure(id, error).await?;
            if matches!(error, GatewayApplicationError::Public { code, .. } if code == "session_model_unavailable")
            {
                return Ok(json!({"held":true,"queued":queued}));
            }
            if error.failure_class() == crate::gateway::error::FailureClass::Permanent {
                self.deliver_initiated().await?;
                return Ok(json!({"state":"failed"}));
            }
        }
        self.automation_wake.notify_one();
        // A result another delivery posts is found by its client identity.
        result.map(|mut reply| {
            if reply["held"] == true || reply["state"] == "posted" {
                reply["queued"] = queued;
            }
            reply
        })
    }

    /// Keeps the result until it is posted. `false` when its chat is gone.
    async fn hold_work_result(
        &self,
        parent: Option<String>,
        [chat, key, source, title]: [String; 4],
        payload: Value,
        bypass: bool,
        now: String,
    ) -> Result<bool, GatewayApplicationError> {
        self.storage
            .execute(move |db| {
                if let Some(parent) = parent
                    && let Some(owner) = resolve_owner(db, &parent)?
                    && owner != chat
                {
                    return Err(AppStorageError::new(
                        AppStorageCode::SessionRelocating,
                        "Session context is relocating.",
                    ));
                }
                outbox::enqueue(db, (&key, &chat), &source, "work_result", &title, &payload, &now)?;
                db.execute(
                    "UPDATE app_initiated_messages SET bypass_quiet_hours=?1 WHERE id=?2 AND state='held' AND bypass_quiet_hours<>?1",
                    params![bypass, key],
                )
                .map_err(AppStorageError::sqlite)?;
                db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM chats WHERE id=?1)",
                    [&chat],
                    |row| row.get::<_, bool>(0),
                )
                .map_err(AppStorageError::sqlite)
            })
            .await
            .map_err(app_error)
    }

    async fn result_access(
        &self,
        command: &SendMessageCommand,
    ) -> Result<Value, GatewayApplicationError> {
        let schedule = command
            .request
            .schedule_run
            .as_ref()
            .map(|r| r.automation_id.clone());
        let chat = command.chat_id.clone();
        self.storage
            .read(move |db| {
                if let Some(id) = schedule.filter(|id| !id.is_empty()) {
                    return db
                        .query_row(
                            "SELECT access_mode FROM app_automations WHERE id=?1",
                            [id],
                            |r| r.get::<_, String>(0),
                        )
                        .optional()
                        .map(|mode| mode.map_or_else(|| json!(AccessMode::ReadOnly), Value::String))
                        .map_err(AppStorageError::sqlite);
                }
                let access = super::super::settings::conversation_access_mode(db, &chat)?;
                Ok(json!(super::super::settings::access_mode_name(&access)))
            })
            .await
            .map_err(app_error)
    }

    pub(super) async fn deliver_work_result(
        &self,
        id: String,
    ) -> Result<Value, GatewayApplicationError> {
        let (chat, state, raw) = self.load_work_result(id.clone()).await?;
        if state != "held" {
            return Ok(json!({"state":state}));
        }
        let request: HeldResult = serde_json::from_str(&raw)
            .map_err(|e| GatewayApplicationError::internal_from(e).permanent())?;
        if self.work_retry_pending(id.clone()).await? {
            return Ok(json!({"held":true}));
        }
        let mut command = SendMessageCommand {
            origin: InputOrigin::System,
            chat_id: chat.clone(),
            request: request.into(),
        };
        command.request.schedule_run = command
            .request
            .schedule_run
            .filter(|r| r.unattended || r.connector_event);
        command.request.access_mode = Some(self.result_access(&command).await?);
        command.request.model = None;
        command.request.reasoning_effort = None;
        let gate = self.initiated_gate().await?;
        if !matches!(
            gate.work_hold(
                &chat,
                bypasses_quiet_hours(command.request.schedule_run.as_ref()),
            )
            .map_err(app_error)?,
            Hold::Free
        ) {
            return Ok(json!({"held":true}));
        }
        let Some(_posting) = super::posting::Reservation::claim(self, id.clone())
            .await
            .map_err(app_error)?
        else {
            return Ok(json!({"held":true}));
        };
        let result = self.send_work_result(&id, command).await?;
        let message = result.accepted.as_ref().map(|m| m.id.clone());
        let now = self.dependencies.identity_clock.now_iso();
        self.storage.execute(move |db| {
            db.execute("UPDATE app_initiated_messages SET state='posted',posting=0,reason=NULL,next_attempt_at=NULL,message_id=?1,posted_at=?2 WHERE id=?3 AND state='held'", params![message,now,id])
                .map_err(AppStorageError::sqlite)?;
            super::failures::withdraw(db, &id)?;
            Ok(())
        }).await.map_err(app_error)?;
        serde_json::to_value(result).map_err(GatewayApplicationError::internal_from)
    }
    async fn send_work_result(
        &self,
        id: &str,
        command: SendMessageCommand,
    ) -> Result<crate::gateway::MessageSendResult, GatewayApplicationError> {
        self.work_send_fault(id).await?;
        self.send_message(command).await
    }

    async fn load_work_result(
        &self,
        id: String,
    ) -> Result<(String, String, String), GatewayApplicationError> {
        self.storage
            .read(move |db| {
                db.query_row(
                    "SELECT chat_id,state,payload_json FROM app_initiated_messages WHERE id=?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .map_err(AppStorageError::sqlite)
            })
            .await
            .map_err(app_error)
    }
}
