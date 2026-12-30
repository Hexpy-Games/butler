//! Shared ordering and quiet-hours gate; no persistent composing writes.
use super::super::automations::{CalendarSchedule, timing};
use super::super::{AppApplication, AppStorageError, GatewayApplicationError, app_error};
use chrono::{DateTime, Duration, Timelike};
use parking_lot::Mutex;
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;
use std::{collections::HashMap, sync::Arc};

const COMPOSING_LEASE: i64 = 10;
pub(in crate::gateway::application) type Composing = Arc<Mutex<HashMap<String, String>>>;

pub(in crate::gateway::application) enum Hold {
    Free,
    Busy,
    Typing(String),
    Quiet(String),
    /// Too many woken replies in a row; a message from the user frees it.
    Paused,
    /// The hour's limit of woken replies is reached.
    Later(String),
}
impl Hold {
    pub(in crate::gateway::application) fn until(self) -> Option<String> {
        match self {
            Self::Typing(at) | Self::Quiet(at) | Self::Later(at) => Some(at),
            _ => None,
        }
    }
}

pub(in crate::gateway::application) struct Gate {
    pub(super) now: String,
    pub(super) tz: String,
    pub(in crate::gateway::application) language: String,
    start: String,
    end: String,
    composing: Composing,
}
impl AppApplication {
    pub(in crate::gateway::application) async fn initiated_gate(
        &self,
    ) -> Result<Gate, GatewayApplicationError> {
        let settings = self.worker_profile_settings().await?;
        let facts = self.dependencies.settings_facts.snapshot()?;
        let tz = self
            .storage
            .read(move |db| super::super::settings::effective_timezone(db, &facts))
            .await
            .map_err(app_error)?;
        Ok(Gate {
            now: self.dependencies.identity_clock.now_iso(),
            tz,
            language: string(&settings, "language", "en"),
            start: string(&settings, "quiet_hours_start", "22:00"),
            end: string(&settings, "quiet_hours_end", "07:00"),
            composing: self.composing.clone(),
        })
    }

    pub(crate) async fn composing_owned(
        &self,
        chat: String,
    ) -> Result<Value, GatewayApplicationError> {
        let id = chat.clone();
        self.storage
            .read(move |db| {
                db.query_row("SELECT 1 FROM chats WHERE id=?1", [id], |_| Ok(()))
                    .optional()
                    .map_err(AppStorageError::sqlite)?
                    .ok_or_else(|| {
                        AppStorageError::new(
                            super::super::storage::AppStorageCode::SessionNotFound,
                            "Session not found.",
                        )
                    })
            })
            .await
            .map_err(app_error)?;
        let now = DateTime::parse_from_rfc3339(&self.dependencies.identity_clock.now_iso())
            .map_err(GatewayApplicationError::internal_from)?;
        self.composing.lock().insert(
            chat,
            (now + Duration::seconds(COMPOSING_LEASE))
                .with_timezone(&chrono::Utc)
                .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        );
        self.automation_wake.notify_one();
        Ok(serde_json::json!({}))
    }

    pub(in crate::gateway::application) async fn automation_hold(
        &self,
        chat: String,
        trigger: &str,
        now: String,
    ) -> Result<Hold, GatewayApplicationError> {
        let target = chat.clone();
        if self
            .storage
            .read(move |db| relocating(db, &target))
            .await
            .map_err(app_error)?
        {
            return Ok(Hold::Busy);
        }
        if trigger != "scheduled" || chat != "general" {
            return self
                .storage
                .read(move |db| {
                    let busy = stopped(db, &chat)?
                        || super::super::queue_dispatcher::session_has_active_turn(db, &chat)?
                        || queued(db, &chat)?;
                    Ok(if busy { Hold::Busy } else { Hold::Free })
                })
                .await
                .map_err(app_error);
        }
        let mut gate = self.initiated_gate().await?;
        gate.now = now;
        self.storage
            .read(move |db| {
                if stopped(db, &chat)? {
                    return Ok(Hold::Busy);
                }
                gate.hold(db, &chat, false)
            })
            .await
            .map_err(app_error)
    }
}

impl Gate {
    pub(in crate::gateway::application) fn for_admission(
        db: &Connection,
        facts: &super::super::AppSettingsFacts,
        now: &str,
    ) -> Result<Self, AppStorageError> {
        let settings = &facts.native_settings["proactive_settings"];
        Ok(Self {
            now: now.into(),
            tz: super::super::settings::effective_timezone(db, facts)?,
            language: String::new(),
            start: string(settings, "quiet_hours_start", "22:00"),
            end: string(settings, "quiet_hours_end", "07:00"),
            composing: Default::default(),
        })
    }

    pub(super) fn hold(
        &self,
        db: &Connection,
        chat: &str,
        bypass: bool,
    ) -> Result<Hold, AppStorageError> {
        if relocating(db, chat)?
            || super::super::queue_dispatcher::session_has_active_turn(db, chat)?
        {
            return Ok(Hold::Busy);
        }
        if chat != "general" {
            return Ok(Hold::Free);
        }
        // Nothing queued can start in a stopped chat, so a card or note cannot cut into a turn.
        let queued: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM session_queued_messages WHERE chat_id=?1 AND state IN ('queued','dispatching') AND (state='dispatching' OR NOT EXISTS(SELECT 1 FROM session_queue_pauses p WHERE p.chat_id=?1)))", [chat], |r| r.get(0)).map_err(AppStorageError::sqlite)?;
        if queued {
            return Ok(Hold::Busy);
        }
        self.work_hold(chat, bypass)
    }

    pub(super) fn work_hold(&self, chat: &str, bypass: bool) -> Result<Hold, AppStorageError> {
        if chat != "general" {
            return Ok(Hold::Free);
        }
        if let Some(until) = self.typing_until(chat) {
            return Ok(Hold::Typing(until));
        }
        if !bypass && let Some(until) = self.quiet_until()? {
            return Ok(Hold::Quiet(until));
        }
        Ok(Hold::Free)
    }

    pub(super) fn quiet_until(&self) -> Result<Option<String>, AppStorageError> {
        if self.quiet()? {
            return Ok(Some(timing::next(
                &CalendarSchedule {
                    kind: "daily".into(),
                    time: self.end.clone(),
                    weekdays: vec![],
                    tz: self.tz.clone(),
                },
                &self.now,
            )?));
        }
        Ok(None)
    }

    /// The end of the chat's live composing lease.
    pub(super) fn typing_until(&self, chat: &str) -> Option<String> {
        let lease = self.composing.lock().get(chat).cloned();
        lease.filter(|at| at.as_str() > self.now.as_str())
    }

    pub(super) fn local(&self, at: &str) -> Result<chrono::NaiveDateTime, AppStorageError> {
        local(&self.tz, at)
    }

    pub(in crate::gateway::application) fn quiet(&self) -> Result<bool, AppStorageError> {
        let minute = self.local(&self.now)?.time();
        let current = format!("{:02}:{:02}", minute.hour(), minute.minute());
        Ok(if self.start < self.end {
            current >= self.start && current < self.end
        } else {
            current >= self.start || current < self.end
        })
    }
}
pub(super) fn local(zone_name: &str, at: &str) -> Result<chrono::NaiveDateTime, AppStorageError> {
    let now = DateTime::parse_from_rfc3339(at).map_err(|_| timing::invalid())?;
    let bytes = butler_platform::time_zone::zone_rules(zone_name).map_err(|_| timing::invalid())?;
    let zone = tz::TimeZone::from_tz_data(&bytes).map_err(|_| timing::invalid())?;
    let offset = zone
        .find_local_time_type(now.timestamp())
        .map_err(|_| timing::invalid())?
        .ut_offset();
    now.naive_utc()
        .checked_add_signed(Duration::seconds(i64::from(offset)))
        .ok_or_else(timing::invalid)
}

fn string(settings: &Value, key: &str, default: &str) -> String {
    settings[key].as_str().unwrap_or(default).to_owned()
}

pub(super) fn stopped(db: &Connection, chat: &str) -> Result<bool, AppStorageError> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM session_queue_pauses WHERE chat_id=?1)",
        [chat],
        |r| r.get(0),
    )
    .map_err(AppStorageError::sqlite)
}

pub(super) fn queued(db: &Connection, chat: &str) -> Result<bool, AppStorageError> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM session_queued_messages WHERE chat_id=?1 AND state IN ('queued','dispatching'))",
        [chat],
        |r| r.get(0),
    ).map_err(AppStorageError::sqlite)
}

pub(super) fn relocating(db: &Connection, chat: &str) -> Result<bool, AppStorageError> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM app_session_context_gate WHERE session_id=?1 AND owner_kind='relocate')",
        [chat],
        |r| r.get(0),
    ).map_err(AppStorageError::sqlite)
}
