//! Claim-fenced App projection of transport final results.

mod ended;
pub(super) mod unreported;
pub(super) use ended::check_owner;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value, json};

use super::{final_candidate::FinalCandidate, staging};
use crate::gateway::application::storage::AppStorageCode;
use crate::gateway::application::{
    MaterializedResponderFile, automations,
    events::EventSubscribers,
    queue::{self, QueuedTurnClaimStatus},
    read_model, retry,
    storage::AppStorageError,
};

pub(super) struct FinalApply<'a> {
    pub facts: &'a crate::gateway::application::AppSettingsFacts,
    pub language: crate::gateway::ui_language::UiLanguage,
    pub files: Vec<MaterializedResponderFile>,
    pub reply_id: &'a str,
    pub now: &'a str,
    pub subscribers: &'a EventSubscribers,
    pub checkpoint: Option<&'a super::checkpoint::Checkpoint>,
    pub turn_event_ids: super::final_turn_events::FinalTurnEventIds,
}

/// Library output rows share the fenced final-message transaction.
pub(super) fn apply_library(
    db: &mut Connection,
    input: &FinalCandidate,
    apply: FinalApply<'_>,
    outputs: Vec<Value>,
) -> Result<bool, AppStorageError> {
    let mut tx = db.savepoint().map_err(AppStorageError::sqlite)?;
    let outcome = self::apply(
        tx.savepoint().map_err(AppStorageError::sqlite)?,
        input,
        apply,
        !outputs.is_empty(),
    )?;
    if outcome {
        for item in outputs {
            super::super::library::save(&tx, &item)?;
        }
    }
    tx.commit().map_err(AppStorageError::sqlite)?;
    Ok(outcome)
}

fn apply(
    tx: rusqlite::Savepoint<'_>,
    input: &FinalCandidate,
    mut apply: FinalApply<'_>,
    has_library_outputs: bool,
) -> Result<bool, AppStorageError> {
    let ended::Gate::Apply { ended, current } = ended::gate(&tx, input)? else {
        return ended::retire(tx, input, &apply);
    };
    let current_existing: Option<String>=tx.query_row(
        "SELECT id FROM app_owned_messages WHERE chat_id=?1 AND turn_id=?2 AND role='assistant' AND status<>'delivered' ORDER BY rowid DESC LIMIT 1",
        params![input.chat_id,input.turn_id],|row|row.get(0)).optional().map_err(AppStorageError::sqlite)?;
    if current_existing != input.existing_message_id {
        return Err(AppStorageError::new(
            AppStorageCode::AppProjectionMessageChanged,
            "Assistant message changed during artifact materialization.",
        ));
    }
    let unreported = !has_library_outputs && unreported::applies(&tx, input, &apply.files, ended)?;
    if unreported {
        unreported::project(&tx, input, &apply)?;
    } else if !visible_result(&tx, input, &apply.files)? || input.no_visible_reply {
        if ended && !current {
            return ended::retire(tx, input, &apply);
        }
        project_unanswered(&tx, input, &apply)?;
    } else {
        project_visible(&tx, input, &mut apply, ended, current_existing.as_deref())?;
    }
    tx.execute(
        "UPDATE turns SET outside_text=?1 WHERE id=?2",
        params![input.outside_text, input.turn_id],
    )
    .map_err(AppStorageError::sqlite)?;
    staging::delete(&tx, &input.action_id)?;
    staging::mark(
        &tx,
        &input.action_id,
        &input.event_id,
        &input.chat_id,
        apply.now,
    )?;
    if !unreported || !automations::scheduler_started(&tx, &input.turn_id)? {
        tx.execute(
            "UPDATE chats SET updated_at=?1 WHERE id=?2",
            params![apply.now, input.chat_id],
        )
        .map_err(AppStorageError::sqlite)?;
    }
    if let Some(checkpoint) = apply.checkpoint {
        super::checkpoint::save(&tx, checkpoint, apply.now)?;
    }
    tx.commit().map_err(AppStorageError::sqlite)?;
    Ok(true)
}

fn project_visible(
    tx: &Connection,
    input: &FinalCandidate,
    apply: &mut FinalApply<'_>,
    ended: bool,
    current_existing: Option<&str>,
) -> Result<(), AppStorageError> {
    let message_id = current_existing.unwrap_or(apply.reply_id);
    super::final_turn_events::append_if_missing(
        tx,
        apply.subscribers,
        &super::final_turn_events::TurnEventInput {
            session_id: &input.chat_id,
            turn_id: &input.turn_id,
            kind: "message.final.started",
            payload: object_value(&json!({"safeLabel":"Preparing final answer"}))?,
            event_id: &apply.turn_event_ids.started,
            created_at: apply.now,
        },
    )?;
    save_message(
        tx,
        input,
        (apply.now, apply.facts, ended),
        message_id,
        current_existing.is_some(),
    )?;
    if ended {
        retry::delete_assistant_messages(
            tx,
            apply.subscribers,
            &input.turn_id,
            &input.chat_id,
            apply.now,
        )?;
    }
    attach_files(
        tx,
        &input.chat_id,
        message_id,
        std::mem::take(&mut apply.files),
    )?;
    for (position, detail) in input.changed_files.iter().enumerate() {
        tx.execute("INSERT INTO message_changed_files(message_id,position,safe_path_label,detail_json) VALUES(?1,?2,?3,?4)",
            params![message_id,position,detail.get("path").and_then(Value::as_str).unwrap_or(""),detail.to_string()]).map_err(AppStorageError::sqlite)?;
    }
    super::final_turn_events::append_if_missing(
        tx,
        apply.subscribers,
        &super::final_turn_events::TurnEventInput {
            session_id: &input.chat_id,
            turn_id: &input.turn_id,
            kind: "message.final.completed",
            payload: object_value(
                &json!({"safeLabel":"Final answer ready","textChars":input.text.encode_utf16().count()}),
            )?,
            event_id: &apply.turn_event_ids.completed,
            created_at: apply.now,
        },
    )?;
    tx.execute("UPDATE turns SET state='delivered',safe_status_label='Delivered',safe_error_code=NULL,retryable=0,cancellable=0,updated_at=?1 WHERE id=?2",params![apply.now,input.turn_id]).map_err(AppStorageError::sqlite)?;
    complete_delivery(tx, input, apply, Some(message_id))?;
    if let Some(message) = ended::message_event(tx, &input.chat_id, message_id)? {
        super::super::events::append(
            tx,
            apply.subscribers,
            if current_existing.is_some() {
                "message.updated"
            } else {
                "message.created"
            },
            Some(&input.turn_id),
            object_value(&json!({"message":message}))?,
            apply.now,
        )?;
    }
    Ok(())
}

fn complete_delivery(
    tx: &Connection,
    input: &FinalCandidate,
    apply: &FinalApply<'_>,
    message_id: Option<&str>,
) -> Result<(), AppStorageError> {
    append_turn_state_changed(
        tx,
        apply.subscribers,
        &input.chat_id,
        &input.turn_id,
        apply.now,
    )?;
    let completion_payload = super::handoffs::record_delivery(tx, input, apply.now)?;
    super::final_turn_events::append_if_missing(
        tx,
        apply.subscribers,
        &super::final_turn_events::TurnEventInput {
            session_id: &input.chat_id,
            turn_id: &input.turn_id,
            kind: "turn.completed",
            payload: completion_payload,
            event_id: &apply.turn_event_ids.turn_completed,
            created_at: apply.now,
        },
    )?;
    settle(
        tx,
        apply.subscribers,
        input,
        "",
        message_id,
        apply.now,
        apply.language,
    )?;
    Ok(())
}

fn project_unanswered(
    tx: &Connection,
    input: &FinalCandidate,
    apply: &FinalApply<'_>,
) -> Result<(), AppStorageError> {
    super::final_turn_events::append_if_missing(
        tx,
        apply.subscribers,
        &super::final_turn_events::TurnEventInput {
            session_id: &input.chat_id,
            turn_id: &input.turn_id,
            kind: "turn.failed",
            payload: object_value(&json!({
                "safeLabel":"No visible answer",
                "safeErrorCode":"no_visible_result"
            }))?,
            event_id: &apply.turn_event_ids.failed,
            created_at: apply.now,
        },
    )?;
    tx.execute("UPDATE turns SET state='failed',safe_status_label='Failed',safe_error_code='no_visible_result',retryable=0,cancellable=0,updated_at=?1 WHERE id=?2",params![apply.now,input.turn_id]).map_err(AppStorageError::sqlite)?;
    append_turn_state_changed(
        tx,
        apply.subscribers,
        &input.chat_id,
        &input.turn_id,
        apply.now,
    )?;
    settle(
        tx,
        apply.subscribers,
        input,
        "no_visible_result",
        None,
        apply.now,
        apply.language,
    )?;
    Ok(())
}

fn settle(
    db: &Connection,
    subscribers: &EventSubscribers,
    input: &FinalCandidate,
    error: &str,
    message: Option<&str>,
    now: &str,
    language: crate::gateway::ui_language::UiLanguage,
) -> Result<(), AppStorageError> {
    if message.is_none() && !error.is_empty() {
        super::non_final::fail_unanswered(
            db,
            subscribers,
            &input.chat_id,
            &input.turn_id,
            now,
            language.as_str(),
        )?;
    }
    if matches!(
        queue::claim_status(
            db,
            &input.chat_id,
            &input.turn_id,
            input.claim_id.as_deref()
        )?,
        QueuedTurnClaimStatus::Unlinked | QueuedTurnClaimStatus::Terminal
    ) {
        return Ok(());
    }
    let claim = input.claim_id.as_deref().ok_or_else(|| {
        AppStorageError::new(
            AppStorageCode::QueuedMessageClaimMissing,
            "Queued result omitted its claim.",
        )
    })?;
    if !queue::settle(
        db,
        &input.chat_id,
        &input.turn_id,
        claim,
        message,
        (!error.is_empty()).then_some(error),
        now,
    )? {
        return Err(AppStorageError::new(
            AppStorageCode::QueuedMessageClaimLost,
            "Queued message claim was lost.",
        ));
    }
    let action = if error.is_empty() {
        "dispatched"
    } else {
        "failed"
    };
    let mut payload = object_value(&json!({
        "session_id":input.chat_id,
        "turn_id":input.turn_id,
        "action":action
    }))?;
    if let Some(message) = message {
        payload.insert("result_message_id".into(), message.into());
    }
    if !error.is_empty() {
        payload.insert("safe_error_code".into(), error.into());
    }
    super::super::events::append(
        db,
        subscribers,
        "session_queue.changed",
        Some(&input.turn_id),
        payload,
        now,
    )?;
    Ok(())
}
fn attach_files(
    db: &Connection,
    chat: &str,
    message: &str,
    files: Vec<MaterializedResponderFile>,
) -> Result<(), AppStorageError> {
    // A card is keyed by the chat its message was recorded under, as the read
    // side does; a clear shows that row in an archive without moving it.
    let recorded: String = db
        .query_row(
            "SELECT chat_id FROM messages WHERE id=?1",
            [message],
            |row| row.get(0),
        )
        .map_err(AppStorageError::sqlite)?;
    for (position, file) in files.into_iter().take(12).enumerate() {
        db.execute("INSERT INTO message_files(id,owner_session_id,message_id,kind,mime_type,safe_name,size_bytes,sha256,storage_name,created_at,source_label,deliverable,title,origin_path) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",params![file.id,chat,message,file.kind,file.mime_type,file.safe_name,file.size_bytes,file.sha256,file.storage_name,file.created_at,file.source_label,file.deliverable,file.title,file.origin_path]).map_err(AppStorageError::sqlite)?;
        db.execute(
            "INSERT INTO message_attachments(message_id,file_id,position) VALUES(?1,?2,?3)",
            params![message, file.id, position],
        )
        .map_err(AppStorageError::sqlite)?;
        if file.deliverable {
            let key = file
                .source_label
                .unwrap_or_else(|| format!("file:{}", file.id));
            super::super::library::deliverable(
                db,
                &recorded,
                &key,
                &file.id,
                file.title.as_deref(),
            )?;
        }
    }
    Ok(())
}
fn append_turn_state_changed(
    db: &Connection,
    subscribers: &EventSubscribers,
    chat_id: &str,
    turn: &str,
    now: &str,
) -> Result<(), AppStorageError> {
    let turn_view = read_model::exact_turn(db, turn)?
        .filter(|row| row.chat_id == chat_id)
        .ok_or_else(|| {
            AppStorageError::new(
                AppStorageCode::ProjectedTurnMissing,
                "Projected Turn was not found.",
            )
        })?;
    super::super::events::append(
        db,
        subscribers,
        "turn.state_changed",
        Some(turn),
        object_value(&json!({"turn":turn_view}))?,
        now,
    )
    .map(|_| ())
}

fn object_value(value: &Value) -> Result<Map<String, Value>, AppStorageError> {
    value.as_object().cloned().ok_or_else(|| {
        AppStorageError::new(
            AppStorageCode::AppProjectionPayloadInvalid,
            "Projection payload is invalid.",
        )
    })
}

fn save_message(
    db: &Connection,
    input: &FinalCandidate,
    delivery: (&str, &crate::gateway::application::AppSettingsFacts, bool),
    message_id: &str,
    existing: bool,
) -> Result<(), AppStorageError> {
    let (now, facts, ended) = delivery;
    // A reply of an ended turn is not offered for acceptance.
    let plan = input.plan.as_ref();
    let plan = plan.filter(|plan| !ended || plan["kind"] != "proposal");
    let plan = plan.map(Value::to_string);
    super::super::initiated::save_reply_quiet(db, &input.turn_id, facts, now)?;
    if existing {
        db.execute("UPDATE messages SET text=?1,status='delivered',updated_at=?2,safe_error_code=NULL,retryable=0,plan_json=?3,blocks_json=?5 WHERE id=?4",
                params![input.text,now,plan,message_id,input.answer_blocks.as_ref().map(Value::to_string)]).map_err(AppStorageError::sqlite)?;
        db.execute(
            "DELETE FROM message_attachments WHERE message_id=?1",
            [message_id],
        )
        .map_err(AppStorageError::sqlite)?;
        db.execute(
            "DELETE FROM message_changed_files WHERE message_id=?1",
            [message_id],
        )
        .map_err(AppStorageError::sqlite)?;
    } else {
        db.execute("INSERT INTO messages(id,chat_id,turn_id,role,text,status,created_at,updated_at,retryable,plan_json,blocks_json) VALUES(?1,?2,?3,'assistant',?4,'delivered',?5,?5,0,?6,?7)",
                params![message_id,input.chat_id,input.turn_id,input.text,now,plan,input.answer_blocks.as_ref().map(Value::to_string)]).map_err(AppStorageError::sqlite)?;
    }
    super::super::storage::history::found::save(
        db,
        message_id,
        &input.chat_id,
        &input.text,
        input.answer_blocks.as_ref(),
        now,
    )?;
    super::super::documents::bind_reply(
        db,
        &input.chat_id,
        input.reply_to_message_id.as_deref(),
        message_id,
    )?;
    super::super::documents::deliver_reply(db, &input.chat_id, message_id, &input.documents)?;
    Ok(())
}

fn visible_result(
    db: &Connection,
    input: &FinalCandidate,
    files: &[MaterializedResponderFile],
) -> Result<bool, AppStorageError> {
    Ok(super::super::documents::has_deliverable(
        db,
        &input.chat_id,
        input.reply_to_message_id.as_deref(),
    )? || !input.text.is_empty()
        || !files.is_empty()
        || !input.outputs.is_empty()
        || !input.documents.is_empty()
        || !input.changed_files.is_empty()
        || input.plan.is_some()
        || input.answer_blocks.is_some()
        || has_limitations(input))
}

fn has_limitations(input: &FinalCandidate) -> bool {
    input.delivery_metadata.as_ref().is_some_and(|metadata| {
        metadata
            .get("limitation_codes")
            .and_then(Value::as_array)
            .is_some_and(|codes| !codes.is_empty())
    })
}
