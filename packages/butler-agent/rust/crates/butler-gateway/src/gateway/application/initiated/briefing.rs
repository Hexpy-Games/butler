use std::sync::atomic::Ordering;

use serde_json::Value;

use super::super::{AppApplication, AppStorageError, GatewayApplicationError, app_error};
use super::{Gate, outbox};
use crate::gateway::ApplicationFuture;

pub(super) mod clock;
mod compose;
mod sources;
pub(super) mod store;
mod wording;

pub trait AppBriefingPort: Send + Sync + 'static {
    fn context(&self) -> ApplicationFuture<Value>;
}

struct Settings {
    times: Vec<String>,
}

impl Settings {
    fn read(native: &Value) -> Option<Self> {
        if native["enabled"] == false {
            return None;
        }
        let mut times: Vec<_> = native["times"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|time| {
                chrono::NaiveTime::parse_from_str(time, "%H:%M")
                    .is_ok_and(|parsed| parsed.format("%H:%M").to_string() == *time)
            })
            .map(str::to_owned)
            .collect();
        if times.is_empty() {
            times.push("08:00".into());
        }
        Some(Self { times })
    }
}

struct Writing(AppApplication);

impl Drop for Writing {
    fn drop(&mut self) {
        self.0.briefing_writing.store(false, Ordering::Release);
        self.0.automation_wake.notify_one();
    }
}

impl AppApplication {
    pub(in crate::gateway::application) async fn next_briefing_due(
        &self,
    ) -> Result<Option<String>, GatewayApplicationError> {
        if self.briefing_writing.load(Ordering::Acquire) {
            return Ok(None);
        }
        let facts = self.dependencies.settings_facts.snapshot()?;
        let Some(settings) = Settings::read(&facts.native_settings["briefing"]) else {
            return Ok(None);
        };
        let now = self.dependencies.identity_clock.now_iso();
        self.storage
            .read(move |db| {
                let gate = Gate::for_admission(db, &facts, &now)?;
                let Some((_, preparation)) = store::slot(db, &gate, &settings)? else {
                    return Ok(Some(now));
                };
                let retry = store::pending(db)?
                    .map(|row| row.ready_at(&gate))
                    .transpose()?;
                Ok(Some(retry.map_or_else(
                    || preparation.clone(),
                    |retry| retry.min(preparation.clone()),
                )))
            })
            .await
            .map_err(app_error)
    }

    pub(in crate::gateway::application) async fn start_briefing(
        &self,
    ) -> Result<(), GatewayApplicationError> {
        if self.briefing_writing.load(Ordering::Acquire)
            || self.dependencies.service_shutdown.is_cancelled()
        {
            return Ok(());
        }
        let _settings_update = self.settings_update_lock.lock().await;
        if self.briefing_writing.load(Ordering::Acquire) {
            return Ok(());
        }
        let facts = self.dependencies.settings_facts.snapshot()?;
        let Some(settings) = Settings::read(&facts.native_settings["briefing"]) else {
            return Ok(());
        };
        let now = self.dependencies.identity_clock.now_iso();
        let (gate, slot, ready) = self
            .storage
            .read(move |db| {
                let mut gate = Gate::for_admission(db, &facts, &now)?;
                gate.language = super::super::settings::ui_language(db, &facts)?
                    .as_str()
                    .into();
                let slot = store::slot(db, &gate, &settings)?;
                let ready = ready_pending(db, &gate)?;
                Ok((gate, slot, ready))
            })
            .await
            .map_err(app_error)?;
        let ready = match slot {
            None => {
                let now = gate.now;
                return self
                    .storage
                    .execute(move |db| store::mark(db, &now, true))
                    .await
                    .map_err(app_error);
            }
            Some((due, at)) if at <= gate.now => self
                .storage
                .execute(move |db| {
                    store::prepare(db, &due, &gate)?;
                    ready_pending(db, &gate)
                })
                .await
                .map_err(app_error)?,
            Some(_) => ready,
        };
        if let Some(row) = ready {
            self.briefing_writing.store(true, Ordering::Release);
            let writing = Writing(self.clone_handle());
            tokio::spawn(async move {
                let attempts = row.attempts + 1;
                if writing.0.write_briefing(row).await.is_err() {
                    tracing::warn!(
                        category = "proactive",
                        event = "briefing.write_failed",
                        attempts
                    );
                }
            });
        }
        Ok(())
    }

    async fn write_briefing(&self, row: store::Pending) -> Result<(), GatewayApplicationError> {
        let shutdown = self.dependencies.service_shutdown.clone();
        let facts = self.dependencies.settings_facts.snapshot()?;
        let now = self.dependencies.identity_clock.now_iso();
        let due = row.due.clone();
        let read_at = now.clone();
        let stop = shutdown.clone();
        let Some((gate, local)) = self
            .storage
            .execute(move |db| {
                if stop.is_cancelled()
                    || Settings::read(&facts.native_settings["briefing"]).is_none()
                {
                    return Ok(None);
                }
                let mut gate = Gate::for_admission(db, &facts, &read_at)?;
                gate.language = super::super::settings::ui_language(db, &facts)?
                    .as_str()
                    .into();
                if row.ready_at(&gate)? > read_at || !store::attempt(db, &row, &read_at)? {
                    return Ok(None);
                }
                let local = gate.local(row.due.as_str().max(&read_at))?;
                Ok(Some((gate, local)))
            })
            .await
            .map_err(app_error)?
        else {
            return Ok(());
        };

        let day = local.date().to_string();
        let read = self.read_briefing(&gate, &day).await?;
        if read.sections.is_empty() {
            return self
                .storage
                .execute(move |db| {
                    if !shutdown.is_cancelled() {
                        store::empty(db, &due, &now)?;
                    }
                    Ok(())
                })
                .await
                .map_err(app_error);
        }
        let mail = read
            .sections
            .iter()
            .find(|section| section.key == "mail")
            .into_iter()
            .flat_map(|section| &section.items)
            .map(|item| item.report.id.clone())
            .collect();
        let report = tokio::select! {
            biased;
            () = shutdown.cancelled() => return Ok(()),
            result = self.compose_briefing(&gate, local, read) => result?,
        };
        let written = store::Written {
            due,
            read_at: now,
            day,
            language: gate.language,
            report,
            mail,
        };
        self.storage
            .execute(move |db| {
                if !shutdown.is_cancelled() {
                    store::send(db, written)?;
                }
                Ok(())
            })
            .await
            .map_err(app_error)
    }

    async fn read_briefing(&self, gate: &Gate, day: &str) -> Result<Read, GatewayApplicationError> {
        let now = gate.now.clone();
        let day = day.to_owned();
        let (period, mail_from, covered, first, openings) = self
            .storage
            .read(move |db| {
                let (period, mail_from, covered) = store::period(db, &now)?;
                let first = store::first_of_day(db, &day)?;
                let openings = store::openings(db, None, 3)?
                    .into_iter()
                    .map(|(_, _, payload)| payload["report"]["summary"].clone())
                    .collect();
                Ok((period, mail_from, covered, first, openings))
            })
            .await
            .map_err(app_error)?;
        let (decide, new_ask) = sources::decisions(self, &covered).await?;
        let epics = sources::epics(self, &period, &gate.language).await?;
        let now = gate.now.clone();
        let language = gate.language.clone();
        let from = period.clone();
        let zone = gate.tz.clone();
        let (sections, period) = self
            .storage
            .read(move |db| {
                let exclude = decide
                    .items
                    .iter()
                    .filter_map(|item| item.report.reference.as_ref()?.session_id.as_deref())
                    .collect::<Vec<_>>();
                let (chats, new_chat) = sources::chats(db, &from, &now, &exclude, &language)?;
                let schedules = sources::schedules(db, &from, &now, &language)?;
                let mail = sources::mail(db, &mail_from, &now)?;
                let new = new_ask
                    || new_chat
                    || [&epics, &schedules, &mail]
                        .iter()
                        .any(|section| !section.items.is_empty());
                let mut sections: Vec<_> = today::read(db).into_iter().collect();
                if new {
                    sections.extend([decide, chats, epics, schedules, mail]);
                }
                let period = (
                    super::gate::local(&zone, &from)?,
                    super::gate::local(&zone, &now)?,
                );
                Ok((sections, period))
            })
            .await
            .map_err(app_error)?;
        Ok(Read {
            period,
            first,
            openings,
            sections,
        })
    }

    async fn compose_briefing(
        &self,
        gate: &Gate,
        at: chrono::NaiveDateTime,
        read: Read,
    ) -> Result<butler_runtime::capabilities::report_block::ReportBlock, GatewayApplicationError>
    {
        let context = self.dependencies.briefing.context().await?;
        let settings = self.worker_profile_settings().await?;
        let prompt = compose::prompt(
            gate,
            at,
            read.period,
            (read.first, read.openings),
            &context,
            &settings,
            &read.sections,
        );
        let result = self
            .dependencies
            .project_dashboard_briefing
            .generate(prompt, self.dependencies.service_shutdown.child_token())
            .await?;
        compose::report(&result, read.sections, &gate.language)
    }
}

struct Read {
    period: (chrono::NaiveDateTime, chrono::NaiveDateTime),
    first: bool,
    openings: Vec<Value>,
    sections: Vec<sources::Section>,
}

fn ready_pending(
    db: &rusqlite::Connection,
    gate: &Gate,
) -> Result<Option<store::Pending>, AppStorageError> {
    if let Some(row) = store::pending(db)?
        && row.ready_at(gate)? <= gate.now
    {
        return Ok(Some(row));
    }
    Ok(None)
}

pub(in crate::gateway::application) fn settings_changed(
    db: &rusqlite::Connection,
    now: &str,
    enabled: Option<bool>,
    times_changed: bool,
) -> Result<(), AppStorageError> {
    if enabled == Some(false) {
        store::merge(db)?;
    }
    if enabled == Some(true) || times_changed {
        store::mark(db, now, enabled == Some(true))?;
    }
    Ok(())
}

mod today {
    pub(super) fn read(_db: &rusqlite::Connection) -> Option<super::sources::Section> {
        None
    }
}
