//! Message admission, durable reservation, claim, and native enqueue flow.

use rusqlite::params;

use super::*;
use super::{
    admission_identity::{input_digest, serialize_optional, stable_client_id},
    initiated::command_event,
    queue::QueueReservation,
    service::assert_scope,
    sessions::identity::resolve_owner,
};
use crate::gateway::application::storage::AppStorageCode;
use crate::gateway::{InputOrigin, MessageContentPart};
use butler_turn::btcc::ControlResolution;

pub(super) struct ResolvedAppAdmission {
    pub text: String,
    pub controls: ControlResolution,
}

impl AppApplication {
    pub(super) async fn send(
        &self,
        command: SendMessageCommand,
    ) -> Result<MessageSendResult, GatewayApplicationError> {
        Box::pin(self.send_with_attachment_source(command, None, None)).await
    }

    pub(super) async fn send_with_reused_attachments(
        &self,
        command: SendMessageCommand,
        source_user_message_id: String,
        source_turn_id: String,
    ) -> Result<MessageSendResult, GatewayApplicationError> {
        Box::pin(self.send_with_attachment_source(
            command,
            Some(source_user_message_id),
            Some(source_turn_id),
        ))
        .await
    }

    #[tracing::instrument(name = "turn.admit", skip_all, fields(trace_root = true, chat_id = %command.chat_id), err)]
    async fn send_with_attachment_source(
        &self,
        mut command: SendMessageCommand,
        reused_from_message_id: Option<String>,
        retry_source_turn: Option<String>,
    ) -> Result<MessageSendResult, GatewayApplicationError> {
        command
            .request
            .persist_editor_metadata()
            .map_err(GatewayApplicationError::internal_from)?;
        if command.request.subsession_result.is_none() {
            self.retry_model_results(command.chat_id.clone()).await?;
        }
        self.recover_expired().await?;
        // An old approval of a reopened chat closes before new work can raise its own.
        super::sessions::cleanup::complete_archive_logged(self, command.chat_id.clone()).await;
        let chat_id = command.chat_id.clone();
        let request = command.request.clone();
        let settings_facts = self.dependencies.settings_facts.snapshot()?;
        let client_id = stable_client_id(
            request.client_message_id.as_ref(),
            &*self.dependencies.identity_clock,
        )?;
        let inspect_chat = chat_id.clone();
        let inspect_client = client_id.clone();
        let inspect_request = request.clone();
        let inspect_reused_from = reused_from_message_id;
        let inspected = self
            .storage
            .execute(move |db| {
                admission::inspect_with_attachment_source(
                    db,
                    &inspect_chat,
                    &inspect_client,
                    &inspect_request,
                    inspect_reused_from.as_deref(),
                )
            })
            .await
            .map_err(app_error)?;
        if let Some(replay) = inspected.replay.as_ref() {
            if !replay.matches(&request, &inspected.prepared)? {
                return Err(public(
                    409,
                    "queued_message_identity_conflict",
                    "This client message id was already accepted with different input.",
                ));
            }
            let controls_json = replay.controls_json.as_deref().ok_or_else(|| {
                public(
                    500,
                    "turn_control_resolution_invalid",
                    "Turn controls are unavailable.",
                )
            })?;
            let controls = settings::resolution_from_persisted(controls_json).map_err(app_error)?;
            return self
                .dispatch(
                    &chat_id,
                    &client_id,
                    ResolvedAppAdmission {
                        text: inspected.prepared.text,
                        controls,
                    },
                )
                .await;
        }
        self.send_new(
            chat_id,
            client_id,
            request,
            inspected,
            settings_facts,
            (command.origin, retry_source_turn),
        )
        .await
    }

    async fn send_new(
        &self,
        chat_id: String,
        client_id: String,
        request: crate::gateway::MessageSendRequest,
        inspected: admission::Inspected,
        settings_facts: Arc<AppSettingsFacts>,
        (origin, retry_source_turn): (InputOrigin, Option<String>),
    ) -> Result<MessageSendResult, GatewayApplicationError> {
        let hook_context_json = self
            .prompt_hook(&chat_id, &client_id, &request, &inspected)
            .await?;
        let mut prepared = inspected.prepared;
        let has_project_refs = request.content_parts.as_ref().is_some_and(|content| {
            content
                .parts
                .iter()
                .any(|part| matches!(part, MessageContentPart::ProjectSourceRef { .. }))
        });
        let sources = self
            .resolve_project_sources(&inspected.chat, request.content_parts.as_ref())
            .await?;
        if has_project_refs && sources.as_array().is_none_or(Vec::is_empty) {
            return Err(public(
                503,
                "project_sources_unavailable",
                "Project sources are unavailable.",
            ));
        }
        prepared.project_sources = sources;
        let digest = input_digest(&request, &prepared)?;
        let queued_id = format!("queued-{}", self.dependencies.identity_clock.new_uuid());
        let created_at = self.dependencies.identity_clock.now_iso();
        let reservation_base = QueueReservation {
            origin,
            id: queued_id.clone(),
            chat_id: chat_id.clone(),
            text: prepared.text.clone(),
            client_message_id: client_id.clone(),
            input_identity_digest: digest,
            control_resolution_json: String::new(),
            controls_json: String::new(),
            attachments_json: stringify(&prepared.attachments)?,
            content_parts_json: serialize_optional(request.content_parts.as_ref())?,
            project_source_refs_json: stringify(&prepared.project_sources)?,
            hook_context_json,
            created_at: created_at.clone(),
        };
        let (inserted, resolved) = self
            .reserve_send(
                reservation_base,
                prepared.project_sources.clone(),
                request.clone(),
                settings_facts,
                retry_source_turn,
            )
            .await?;
        let prepared = ResolvedAppAdmission {
            text: prepared.text,
            controls: resolved,
        };
        let title_model = prepared.controls.model.clone();
        if inserted {
            self.complete_visual_admission(&chat_id, &queued_id, &title_model, inspected.files)
                .await?;
        }
        let result = self.dispatch(&chat_id, &client_id, prepared).await;
        if inserted
            && result.as_ref().is_ok_and(|sent| sent.accepted.is_some())
            && request.subsession_result.is_none()
        {
            self.organize_session(chat_id.clone(), title_model.clone());
            self.generate_session_title(chat_id, title_model);
        }
        result
    }

    #[tracing::instrument(name = "turn.enqueue", skip_all, fields(trace_root = true, chat_id = %reservation_base.chat_id, message_id = %reservation_base.client_message_id), err)]
    async fn reserve_send(
        &self,
        reservation_base: QueueReservation,
        sources: Value,
        request: crate::gateway::MessageSendRequest,
        settings_facts: Arc<AppSettingsFacts>,
        retry_source_turn: Option<String>,
    ) -> Result<(bool, ControlResolution), GatewayApplicationError> {
        let mut context = butler_log::TraceContext::current();
        context.enqueued_at =
            Some(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, true));
        let trace_context =
            serde_json::to_string(&context).map_err(GatewayApplicationError::internal_from)?;
        let expected = request.expected_project_id.clone();
        let request_for_resolution = request.clone();
        let subscribers = self.subscribers.clone();
        self.storage
            .execute(move |connection| {
                let transaction = connection.savepoint().map_err(AppStorageError::sqlite)?;
                assert_scope(
                    &transaction,
                    &reservation_base.chat_id,
                    expected.as_deref(),
                    &sources,
                )?;
                if let Some(persisted) = queue::existing_control_resolution(
                    &transaction,
                    &reservation_base.chat_id,
                    &reservation_base.client_message_id,
                    &reservation_base.input_identity_digest,
                )? {
                    let resolution = settings::resolution_from_persisted(&persisted)?;
                    transaction.commit().map_err(AppStorageError::sqlite)?;
                    return Ok((false, resolution));
                }
                let resolved = admission_identity::resolve_message(
                    &transaction,
                    &subscribers,
                    &reservation_base.chat_id,
                    (&request_for_resolution, reservation_base.origin),
                    &settings_facts,
                    &reservation_base.created_at,
                )?;
                let mut reservation = reservation_base;
                reservation.control_resolution_json =
                    stringify(&resolved.persisted).map_err(|source| {
                        AppStorageError::new(
                            AppStorageCode::SettingsJsonFailed,
                            "Settings could not be encoded.",
                        )
                        .with_source(source)
                    })?;
                reservation.controls_json =
                    stringify(&resolved.persisted["controls"]).map_err(|source| {
                        AppStorageError::new(
                            AppStorageCode::SettingsJsonFailed,
                            "Settings could not be encoded.",
                        )
                        .with_source(source)
                    })?;
                let inserted = if let Some(source) = retry_source_turn {
                    retry::consume_fresh_retry(&transaction, &subscribers, &source, &reservation)?
                } else {
                    check_owner(&transaction, &reservation, &request)?;
                    reserve_new(&transaction, &subscribers, &reservation, &resolved)?
                };
                if inserted {
                    transaction
                        .execute(
                            "UPDATE session_queued_messages SET trace_context_json=?1 WHERE id=?2",
                            params![trace_context, reservation.id],
                        )
                        .map_err(AppStorageError::sqlite)?;
                }
                transaction.commit().map_err(AppStorageError::sqlite)?;
                Ok((inserted, resolved.resolution))
            })
            .await
            .map_err(app_error)
    }

    pub(super) async fn complete_visual_admission(
        &self,
        chat_id: &str,
        queued_id: &str,
        model: &str,
        files: Vec<AppMessageFileSnapshot>,
    ) -> Result<(), GatewayApplicationError> {
        let visual = self
            .admit_visual_localized(VisualAdmissionRequest {
                model_ref: model.to_owned(),
                files,
            })
            .await;
        match visual {
            Ok(attachments) => {
                self.finish_visual(chat_id, queued_id, attachments).await?;
            }
            Err(error) => {
                self.fail_admission(chat_id, queued_id, &error).await?;
                return Err(error);
            }
        }
        Ok(())
    }

    #[tracing::instrument(name = "turn.claim", skip_all, fields(trace_root = true, chat_id, message_id = client_id), err)]
    async fn dispatch(
        &self,
        chat_id: &str,
        client_id: &str,
        prepared: ResolvedAppAdmission,
    ) -> Result<MessageSendResult, GatewayApplicationError> {
        // Recovery can publish results before native ingress is ready. Ordinary
        // sends retain normal first-message title and organization admission.
        let wait = prepared.controls.subsession_result.is_some()
            && !self
                .dependencies
                .executor_readiness
                .readiness()?
                .btcc_executor_ready;
        if wait {
            self.queue_wake.chat(chat_id.to_owned()).await?;
            return self.queued_result(chat_id, client_id).await;
        }
        let claim_id = self.dependencies.identity_clock.new_uuid();
        let now = self.dependencies.identity_clock.now_iso();
        let lease = self
            .dependencies
            .identity_clock
            .iso_after_millis(queue::SESSION_QUEUE_LEASE_MILLIS as u64);
        let chat = chat_id.to_owned();
        let client = client_id.to_owned();
        let owner = self.queue_owner.clone();
        let subscribers = self.subscribers.clone();
        let claim = self.storage.execute(move |connection| {
            let id = connection.query_row("SELECT id FROM session_queued_messages WHERE chat_id=?1 AND client_message_id=?2",
                params![chat,client], |row| row.get::<_,String>(0)).map_err(AppStorageError::sqlite)?;
            queue::claim(
                connection,
                &queue::QueueClaim {
                    queued_message_id: id,
                    chat_id: chat,
                    claim_id,
                    claim_owner: owner,
                    lease_expires_at: lease,
                },
                queue::ClaimOrder::Fifo,
                &now,
                &subscribers,
            )
        }).await.map_err(app_error)?;
        let Some(claim) = claim else {
            // Every handle (request handles too) can wake the dispatcher, so a
            // message queued behind others is dispatched in order even when no
            // turn is running to wake it.
            self.queue_wake.chat(chat_id.to_owned()).await?;
            return self.queued_result(chat_id, client_id).await;
        };
        self.start_turn(claim, prepared).await
    }
}

/// Queues a new message; one the user wrote ends a run of woken replies.
pub(super) fn reserve_new(
    db: &rusqlite::Connection,
    subscribers: &EventSubscribers,
    reservation: &QueueReservation,
    resolved: &settings::ResolvedControls,
) -> Result<bool, AppStorageError> {
    let inserted = queue::reserve(db, subscribers, reservation)?;
    if inserted
        && reservation.origin == InputOrigin::User
        && resolved.persisted["message_origin"].is_null()
    {
        command_event::answered(db, &reservation.chat_id)?;
    }
    Ok(inserted)
}

/// A Steward result is admitted only into the chat that now owns its parent runtime session.
fn check_owner(
    db: &rusqlite::Connection,
    reservation: &QueueReservation,
    request: &crate::gateway::MessageSendRequest,
) -> Result<(), AppStorageError> {
    if let Some(parent) = request
        .subsession_result
        .as_ref()
        .and_then(|result| result.parent_session_id.as_deref())
        && let Some(owner) = resolve_owner(db, parent)?
        && owner != reservation.chat_id
    {
        return Err(AppStorageError::new(
            AppStorageCode::SessionRelocating,
            "Session context is relocating.",
        ));
    }
    Ok(())
}
