use crate::gateway::application::message_visibility::background_run;
use crate::gateway::{
    AppEventEnvelope, AppSettingsFactsProvider, AppSetupPort, ButlerAccountRequest,
    GatewayApplicationError,
    application::{AppApplication, AppStorage, AppStorageError, app_error, settings},
};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Clone, Copy)]
enum Status {
    NeedsInput,
    Done,
    Failed,
    ScheduleBlocked,
}

enum Target {
    Session(String),
    Automation(String),
}

struct Push {
    status: Status,
    target: Target,
    turn_id: Option<String>,
}

impl AppApplication {
    /// Sends status notifications for newly published app events.
    pub fn start_push(&self) {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Push>();
        let subscription = self.subscribers.subscribe(Arc::new(move |event| {
            if let Some(push) = push_of(event.envelope()) {
                let _ = tx.send(push);
            }
        }));
        let storage = self.storage.clone();
        let settings_facts = self.dependencies.settings_facts.clone();
        let shutdown = self.dependencies.service_shutdown.clone();
        let setup = self.dependencies.setup.clone();
        tokio::spawn(async move {
            let _subscription = subscription;
            loop {
                tokio::select! {
                    biased;
                    () = shutdown.cancelled() => return,
                    next = rx.recv() => {
                        let Some(push) = next else { return };
                        tokio::select! {
                            () = shutdown.cancelled() => return,
                            () = deliver(&storage, settings_facts.as_ref(), &setup, push) => {}
                        }
                    }
                }
            }
        });
    }
}

fn push_of(event: &AppEventEnvelope) -> Option<Push> {
    let payload = &event.payload;
    let (status, target, turn_id) = match event.event_type.as_str() {
        "pending_asks.changed" if payload.get("state")?.as_str()? == "open" => (
            Status::NeedsInput,
            Target::Session(payload.get("session_id")?.as_str()?.into()),
            None,
        ),
        "turn.state_changed" => {
            let (turn, chat_key, id_key) = match payload.get("turn").and_then(Value::as_object) {
                Some(turn) => (turn, "chat_id", "id"),
                None => (payload, "session_id", "turn_id"),
            };
            let status = match turn.get("state")?.as_str()? {
                "delivered" => Status::Done,
                "failed" | "runtime_fault" => Status::Failed,
                _ => return None,
            };
            (
                status,
                Target::Session(turn.get(chat_key)?.as_str()?.into()),
                Some(turn.get(id_key)?.as_str()?.into()),
            )
        }
        "automation.run"
            if payload.get("attention")?.as_bool()?
                && matches!(
                    payload.get("safe_error_code")?.as_str()?,
                    "schedule_permission_required" | "schedule_signin_off" | "schedule_payment_off"
                ) =>
        {
            (
                Status::ScheduleBlocked,
                Target::Automation(payload.get("automation_id")?.as_str()?.into()),
                None,
            )
        }
        _ => return None,
    };
    Some(Push {
        status,
        target,
        turn_id,
    })
}

/// A live device's push token, language and event kinds (None = all).
type PushTarget = (String, Option<String>, Option<String>);

fn tokens(db: &Connection) -> Result<Vec<PushTarget>, AppStorageError> {
    let mut query = db
        .prepare(
            "SELECT push_token, push_lang, push_kinds FROM paired_devices
             WHERE revoked_at IS NULL AND push_token IS NOT NULL ORDER BY created_at,id",
        )
        .map_err(AppStorageError::sqlite)?;
    query
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .map_err(AppStorageError::sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(AppStorageError::sqlite)
}

pub(super) async fn sync_tokens(storage: AppStorage, setup: Arc<dyn AppSetupPort>) {
    let Ok(devices) = storage
        .read(tokens)
        .await
        .map_err(app_error)
        .inspect_err(log_dropped)
    else {
        return;
    };
    let tokens = devices.into_iter().map(|(token, _, _)| token).collect();
    let _ = setup
        .butler_account(ButlerAccountRequest::PushTokens { tokens })
        .await
        .inspect_err(log_dropped);
}

async fn deliver(
    storage: &AppStorage,
    settings_facts: &dyn AppSettingsFactsProvider,
    setup: &Arc<dyn AppSetupPort>,
    push: Push,
) {
    let Ok(facts) = settings_facts.snapshot() else {
        tracing::warn!(code = "internal", "push dropped");
        return;
    };
    let Ok((lang, skip, devices)) = storage
        .read(move |db| {
            let lang = settings::ui_language(db, &facts)?.as_str();
            let skip = if let Some(id) = push.turn_id {
                db.query_row(concat!(
                    "SELECT COALESCE(json_type(execution_controls_json,'$.subsession_result')='object' OR ",
                    background_run!("execution_controls_json"),
                    " OR fresh_retry_queue_id IS NOT NULL OR quiet=1,0) FROM turns WHERE id=?1"
                ),
                    [id], |row| row.get::<_, bool>(0)).map_err(AppStorageError::sqlite)?
            } else {
                false
            };
            Ok((lang, skip, tokens(db)?))
        })
        .await
        .inspect_err(|error| tracing::warn!(code = error.code(), "push dropped"))
    else {
        return;
    };
    if skip || devices.is_empty() {
        return;
    }
    let kind = match push.status {
        Status::NeedsInput => "needs_input",
        Status::Done => "done",
        Status::Failed => "failed",
        Status::ScheduleBlocked => "schedule_blocked",
    };
    let messages: Vec<Value> = devices
        .iter()
        .filter(|(_, _, kinds)| {
            kinds
                .as_deref()
                .is_none_or(|kinds| kinds.split(',').any(|k| k == kind))
        })
        .map(|(token, device_lang, _)| {
            let lang = device_lang.as_deref().unwrap_or(lang);
            match &push.target {
                Target::Session(id) => json!({"to":token,"kind":kind,"lang":lang,"session_id":id}),
                Target::Automation(id) => {
                    json!({"to":token,"kind":kind,"lang":lang,"automation_id":id})
                }
            }
        })
        .collect();
    if messages.is_empty() {
        return;
    }
    let tokens = devices.into_iter().map(|(token, _, _)| token).collect();
    let Ok(value) = setup
        .butler_account(ButlerAccountRequest::Push { messages, tokens })
        .await
        .inspect_err(log_dropped)
    else {
        return;
    };
    clear_gone(storage, setup, &value).await;
}

fn log_dropped(error: &GatewayApplicationError) {
    let code = match error {
        GatewayApplicationError::Public { code, .. } => code.as_str(),
        GatewayApplicationError::Internal { .. } => "internal",
    };
    match code {
        "butler_account_disabled" | "butler_account_signed_out" => {
            tracing::debug!(code, "push dropped");
        }
        _ => tracing::warn!(code, "push dropped"),
    }
}

async fn clear_gone(storage: &AppStorage, setup: &Arc<dyn AppSetupPort>, value: &Value) {
    let gone: Vec<_> = value["gone"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|token| token.as_str().map(str::to_owned))
        .collect();
    if !gone.is_empty() {
        match storage
            .execute(move |db| {
                gone.into_iter().try_fold(0, |cleared, token| {
                    db.execute(
                        "UPDATE paired_devices SET push_token=NULL, push_lang=NULL, push_kinds=NULL WHERE push_token=?1",
                        [token],
                    )
                    .map(|rows| cleared + rows)
                    .map_err(AppStorageError::sqlite)
                })
            })
            .await
        {
            Ok(cleared) if cleared > 0 => sync_tokens(storage.clone(), setup.clone()).await,
            Ok(_) => {}
            Err(error) => tracing::warn!(code = error.code(), "push dropped"),
        }
    }
}
