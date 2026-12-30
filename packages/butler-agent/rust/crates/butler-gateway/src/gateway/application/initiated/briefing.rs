use std::sync::atomic::Ordering;

use serde_json::Value;

use super::super::{AppApplication, AppStorageError, GatewayApplicationError, app_error};
use super::{Gate, outbox};
use crate::gateway::ApplicationFuture;

pub(super) mod clock;
mod compose;
mod sources;
pub(super) mod store;
mod today;
mod wording;

pub trait AppBriefingPort: Send + Sync + 'static {
    fn context(&self) -> ApplicationFuture<Value>;
    fn weather(&self, lat: f64, lon: f64) -> ApplicationFuture<Option<Value>>;
    fn special_days(
        &self,
        date: chrono::NaiveDate,
        language: String,
    ) -> ApplicationFuture<Vec<BriefingSpecialDay>>;
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct BriefingSpecialDay {
    pub excerpt: String,
    pub turn_id: String,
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
        let facts = self.dependencies.settings_facts.snapshot()?;
        let Some(settings) = Settings::read(&facts.native_settings["briefing"]) else {
            return Ok(());
        };
        let now = self.dependencies.identity_clock.now_iso();
        let place = facts.native_settings["briefing"]["place"]["id"]
            .as_str()
            .map(str::to_owned);
        let (gate, ready) = self
            .storage
            .execute(move |db| {
                let mut gate = Gate::for_admission(db, &facts, &now)?;
                gate.language = super::super::settings::ui_language(db, &facts)?
                    .as_str()
                    .into();
                match store::slot(db, &gate, &settings)? {
                    None => store::mark(db, &now, true)?,
                    Some((due, at)) if at <= gate.now => store::prepare(db, &due, &gate)?,
                    Some(_) => {}
                }
                let ready = ready_pending(db, &gate)?
                    .map(|row| {
                        gate.local(row.due.as_str().max(&gate.now))
                            .map(|local| (row, local))
                    })
                    .transpose()?;
                Ok((gate, ready))
            })
            .await
            .map_err(app_error)?;
        if let Some((row, local)) = ready {
            self.briefing_writing.store(true, Ordering::Release);
            let writing = Writing(self.clone_handle());
            tokio::spawn(async move {
                let attempts = row.attempts + 1;
                if writing
                    .0
                    .write_briefing(row, gate, local, place)
                    .await
                    .is_err()
                {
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

    async fn write_briefing(
        &self,
        row: store::Pending,
        gate: Gate,
        local: chrono::NaiveDateTime,
        place: Option<String>,
    ) -> Result<(), GatewayApplicationError> {
        let shutdown = self.dependencies.service_shutdown.clone();
        if shutdown.is_cancelled() {
            return Ok(());
        }
        let due = row.due;
        let now = gate.now.clone();
        let day = local.date().to_string();
        let read = tokio::select! {
            biased;
            () = shutdown.cancelled() => return Ok(()),
            result = self.read_briefing(&gate, &due, local, place) => result?,
        };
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

    async fn read_briefing(
        &self,
        gate: &Gate,
        due: &str,
        local: chrono::NaiveDateTime,
        place: Option<String>,
    ) -> Result<Read, GatewayApplicationError> {
        let now = gate.now.clone();
        let day = local.date().to_string();
        let (period, mail_from, covered, first, openings) = self
            .storage
            .read(move |db| {
                let (period, mail_from, covered) = store::period(db, &now)?;
                let first = store::first_of_day(db, &day)?;
                let openings = store::openings(db, None, 3)?
                    .into_iter()
                    .map(|(_, payload)| payload["report"]["summary"].clone())
                    .collect();
                Ok((period, mail_from, covered, first, openings))
            })
            .await
            .map_err(app_error)?;
        let (mut decide, new_ask) = sources::decisions(self, &covered, &gate.language).await?;
        let epics = sources::epics(self, &period, &gate.language).await?;
        let now = gate.now.clone();
        let language = gate.language.clone();
        let from = period.clone();
        let zone = gate.tz.clone();
        let (mut sections, period) = self
            .storage
            .read(move |db| {
                sources::decision_texts(db, &mut decide)?;
                let exclude = decide
                    .items
                    .iter()
                    .filter_map(|item| item.report.reference.as_ref())
                    .flat_map(|reference| {
                        [
                            reference.session_id.as_deref(),
                            reference.ask_session_id.as_deref(),
                        ]
                    })
                    .flatten()
                    .collect::<Vec<_>>();
                let (chats, new_chat) = sources::chats(db, &from, &now, &exclude, &language)?;
                let schedules = sources::schedules(db, &from, &now, &language)?;
                let mail = sources::mail(db, &mail_from, &now)?;
                let new = new_ask
                    || new_chat
                    || [&epics, &schedules, &mail]
                        .iter()
                        .any(|section| !section.items.is_empty());
                let sections = if new {
                    vec![decide, chats, epics, schedules, mail]
                } else {
                    Vec::new()
                };
                let period = (
                    super::gate::local(&zone, &from)?,
                    super::gate::local(&zone, &now)?,
                );
                Ok((sections, period))
            })
            .await
            .map_err(app_error)?;
        if first
            && let Some(section) =
                today::read(self, gate, due, local, place, !sections.is_empty()).await
        {
            sections.insert(0, section);
        }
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
        && store::attempt(db, &row, &gate.now)?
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
    if enabled.is_some() {
        store::merge(db, (enabled == Some(false)).then_some(now))?;
    }
    if enabled == Some(true) || times_changed {
        store::mark(db, now, enabled == Some(true))?;
    }
    Ok(())
}
