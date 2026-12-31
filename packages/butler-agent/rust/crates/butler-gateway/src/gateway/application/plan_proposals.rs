//! Accepting a plan proposal: one transaction over the chat's own message.

use std::sync::Arc;

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};

use super::{
    AppApplication, AppSessionControlUpdate, AppSessionControlsView, AppSettingsFacts,
    EventSubscribers, GatewayApplicationError, admission_identity, app_error, events,
    message_visibility::owner_visible, public, queue, queue_view, read_model, service, settings,
    storage::AppStorageError,
};
use crate::gateway::{
    InputOrigin, MessageRecord, MessageSendRequest, SessionQueueView, TurnModel,
    ui_language::UiLanguage,
};

#[derive(Clone, Debug, Serialize)]
pub struct AppPlanProposalAccept {
    pub message: MessageRecord,
    pub controls: AppSessionControlsView,
    pub queue: SessionQueueView,
}

struct Accept {
    chat_id: String,
    message_id: String,
    queued_id: String,
    facts: Arc<AppSettingsFacts>,
    now: String,
    model: TurnModel,
}

enum Outcome {
    Missing,
    Blocked,
    AlreadyAccepted,
    Queued,
}

impl AppApplication {
    pub(super) async fn accept_plan_proposal_owned(
        &self,
        session_id: String,
        message_id: String,
        model: TurnModel,
    ) -> Result<AppPlanProposalAccept, GatewayApplicationError> {
        let outcome = {
            let _update = self.settings_update_lock.lock().await;
            self.dependencies.settings_facts.refresh().await?;
            let input = Accept {
                chat_id: session_id.clone(),
                message_id: message_id.clone(),
                queued_id: format!("queued-{}", self.dependencies.identity_clock.new_uuid()),
                facts: self.dependencies.settings_facts.snapshot()?,
                now: self.dependencies.identity_clock.now_iso(),
                model,
            };
            let subscribers = self.subscribers.clone();
            self.storage
                .execute(move |db| accept(db, &subscribers, &input))
                .await
                .map_err(app_error)?
        };
        match outcome {
            Outcome::Missing => {
                return Err(public(
                    404,
                    "plan_proposal_not_found",
                    "Proposal not found.",
                ));
            }
            Outcome::Blocked => {
                return Err(public(
                    409,
                    "plan_proposal_not_actionable",
                    "This proposal can no longer be accepted.",
                ));
            }
            // The accept is committed, so a queue failure only logs and wakes again.
            Outcome::Queued => {
                if let Err(error) = self.queue_wake.drain_chat(session_id.clone()).await {
                    butler_core::diagnostic!("[gateway] accepted plan was not dispatched: {error}");
                    let _ = self.queue_wake.chat(session_id.clone()).await;
                }
            }
            Outcome::AlreadyAccepted => {
                let _ = self.queue_wake.chat(session_id.clone()).await;
            }
        }
        let chat_id = session_id.clone();
        let message = self
            .storage
            .read(move |db| read_model::exact_message(db, &chat_id, &message_id))
            .await
            .map_err(app_error)?
            .ok_or_else(GatewayApplicationError::internal)?;
        Ok(AppPlanProposalAccept {
            message,
            controls: self
                .get_session_controls_view_owned(session_id.clone())
                .await?,
            queue: self.queue_page(session_id).await?,
        })
    }
}

fn accept(
    db: &mut Connection,
    subscribers: &EventSubscribers,
    input: &Accept,
) -> Result<Outcome, AppStorageError> {
    let tx = db.savepoint().map_err(AppStorageError::sqlite)?;
    let Some((rowid, status)) = proposal(&tx, input)? else {
        return Ok(Outcome::Missing);
    };
    if status == "accepted" {
        return Ok(Outcome::AlreadyAccepted);
    }
    if !actionable(&tx, &input.chat_id, rowid)? {
        return Ok(Outcome::Blocked);
    }
    tx.execute(
        "UPDATE messages SET plan_json=json_set(plan_json,'$.status','accepted'),updated_at=?1 \
         WHERE id=?2",
        params![input.now, input.message_id],
    )
    .map_err(AppStorageError::sqlite)?;
    let mode_off = AppSessionControlUpdate {
        plan_mode: Some(false),
        ..Default::default()
    };
    settings::update_session_controls(
        &tx,
        subscribers,
        &input.facts,
        &input.chat_id,
        &mode_off,
        &input.now,
    )?;
    queue_carry_out(&tx, subscribers, input)?;
    queue::resume(&tx, &input.chat_id)?;
    let message = read_model::exact_message(&tx, &input.chat_id, &input.message_id)?;
    events::append(
        &tx,
        subscribers,
        "message.updated",
        message.as_ref().and_then(|value| value.turn_id.as_deref()),
        service::map(&json!({"message":message}))?,
        &input.now,
    )?;
    tx.commit().map_err(AppStorageError::sqlite)?;
    Ok(Outcome::Queued)
}

/// The row and status of the delivered proposal, seen through the chat's own history.
fn proposal(db: &Connection, input: &Accept) -> Result<Option<(i64, String)>, AppStorageError> {
    db.query_row(
        "SELECT m.rowid,json_extract(m.plan_json,'$.status') FROM app_owned_messages m \
         JOIN chats c ON c.id=m.chat_id \
         WHERE m.id=?1 AND m.chat_id=?2 AND c.archived=0 AND m.role='assistant' \
         AND m.status='delivered' AND CASE WHEN json_valid(m.plan_json) \
         THEN json_extract(m.plan_json,'$.kind') END='proposal'",
        params![input.message_id, input.chat_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
    .map_err(AppStorageError::sqlite)
}

/// No turn runs, no message waits, and neither the person nor a newer proposal followed.
/// A waiting row the queue view hides, or a delegated result, does not count.
fn actionable(db: &Connection, chat_id: &str, rowid: i64) -> Result<bool, AppStorageError> {
    let latest: Option<(String, Option<String>)> = db
        .query_row(
            "SELECT state,safe_error_code FROM turns WHERE chat_id=?1 ORDER BY rowid DESC LIMIT 1",
            [chat_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(AppStorageError::sqlite)?;
    let running = latest.is_some_and(|(state, safe_error)| {
        safe_error.as_deref() != Some("provider_round_timeout")
            && matches!(
                state.as_str(),
                "accepted"
                    | "thinking"
                    | "streaming"
                    | "waiting_for_form"
                    | "waiting_for_tool"
                    | "cancelling"
                    | "retrying"
            )
    });
    if running {
        return Ok(false);
    }
    db.query_row(
        &format!(
            "SELECT NOT EXISTS(SELECT 1 FROM session_queued_messages WHERE chat_id=?1 \
             AND state IN ('queued','dispatching') AND {} \
             AND CASE WHEN json_valid(control_resolution_json) \
             THEN json_extract(control_resolution_json,'$.subsession_result') END IS NULL) \
             AND NOT EXISTS(SELECT 1 FROM app_owned_messages m WHERE m.chat_id=?1 AND m.rowid>?2 \
             AND ((m.role='user' AND {}) OR CASE WHEN json_valid(m.plan_json) \
             THEN json_extract(m.plan_json,'$.kind') END='proposal'))",
            queue_view::VISIBLE,
            owner_visible!()
        ),
        params![chat_id, rowid],
        |row| row.get(0),
    )
    .map_err(AppStorageError::sqlite)
}

/// Queues the App's own message that starts the accepted work.
fn queue_carry_out(
    db: &Connection,
    subscribers: &EventSubscribers,
    input: &Accept,
) -> Result<(), AppStorageError> {
    let text = match settings::ui_language(db, &input.facts)? {
        UiLanguage::Korean => "이 계획대로 진행해 주세요.",
        UiLanguage::English => "Go ahead with this plan.",
    };
    let client_message_id =
        admission_identity::canonical_client_id(&format!("plan-accept-{}", input.message_id));
    let request = MessageSendRequest {
        chat_id: Some(input.chat_id.clone().into()),
        text: Some(text.into()),
        client_message_id: Some(client_message_id.clone().into()),
        model: input.model.model.clone().map(Value::String),
        reasoning_effort: input.model.reasoning_effort.clone().map(Value::String),
        plan_mode: Some(false.into()),
        ..MessageSendRequest::default()
    };
    // Posted by the App, so a permanent delete in the accepted turn still asks.
    let origin = InputOrigin::System;
    let mut resolved = settings::resolve_for_message_send(
        db,
        subscribers,
        &input.chat_id,
        (&request, origin),
        &input.facts,
        &input.now,
    )?;
    resolved.persisted["proposal_message_id"] = input.message_id.clone().into();
    let reservation = queue::QueueReservation {
        origin,
        id: input.queued_id.clone(),
        chat_id: input.chat_id.clone(),
        text: text.to_owned(),
        client_message_id,
        input_identity_digest: format!("plan-accept:{}", input.message_id),
        control_resolution_json: resolved.persisted.to_string(),
        controls_json: resolved.persisted["controls"].to_string(),
        attachments_json: "[]".to_owned(),
        content_parts_json: None,
        project_source_refs_json: "[]".to_owned(),
        hook_context_json: None,
        created_at: input.now.clone(),
    };
    queue::reserve(db, subscribers, &reservation)?;
    events::append(
        db,
        subscribers,
        "session_queue.changed",
        None,
        service::map(&json!({
            "session_id": input.chat_id,
            "queued_message_id": input.queued_id,
            "action": "created"
        }))?,
        &input.now,
    )?;
    Ok(())
}

/// The proposal a queued message carries out, with the stored text whole.
pub(super) fn accepted_proposal(
    db: &Connection,
    queued_id: &str,
) -> Result<Option<Value>, AppStorageError> {
    db.query_row(
        "SELECT json_extract(m.plan_json,'$.title'),m.text,m.turn_id FROM session_queued_messages q \
         JOIN messages m ON m.id=CASE WHEN json_valid(q.control_resolution_json) \
         THEN json_extract(q.control_resolution_json,'$.proposal_message_id') END \
         WHERE q.id=?1",
        [queued_id],
        |row| {
            Ok(json!({
                "title": row.get::<_, String>(0)?,
                "text": row.get::<_, String>(1)?,
                "turn_id": row.get::<_, Option<String>>(2)?,
            }))
        },
    )
    .optional()
    .map_err(AppStorageError::sqlite)
}
