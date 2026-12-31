use chrono::{DateTime, Duration, SecondsFormat, Utc};

use super::super::super::{
    AppStorageError,
    automations::{CalendarSchedule, timing},
};

pub(super) fn offset(at: &str, span: Duration) -> Result<String, AppStorageError> {
    DateTime::parse_from_rfc3339(at)
        .ok()
        .and_then(|at| at.checked_add_signed(span))
        .map(|at| {
            at.with_timezone(&Utc)
                .to_rfc3339_opts(SecondsFormat::Millis, true)
        })
        .ok_or_else(timing::invalid)
}

pub(in crate::gateway::application::initiated) fn late(
    due: &str,
    now: &str,
) -> Result<bool, AppStorageError> {
    Ok(now > offset(due, Duration::minutes(15))?.as_str())
}

fn daily(time: &str, tz: &str) -> CalendarSchedule {
    CalendarSchedule {
        kind: "daily".into(),
        time: time.into(),
        weekdays: vec![],
        tz: tz.into(),
    }
}

pub(super) fn latest_slot(
    times: &[String],
    tz: &str,
    last: &str,
    now: &str,
) -> Result<Option<String>, AppStorageError> {
    let floor = offset(now, Duration::hours(-48) - Duration::milliseconds(1))?;
    let mut latest = None;
    for time in times {
        let rule = daily(time, tz);
        let mut slot = timing::next(&rule, last.max(&floor))?;
        while slot.as_str() <= now {
            latest = Some(latest.map_or_else(|| slot.clone(), |old: String| old.max(slot.clone())));
            slot = timing::next(&rule, &slot)?;
        }
    }
    Ok(latest)
}

pub(super) fn next_slot(
    times: &[String],
    tz: &str,
    last: &str,
    now: &str,
) -> Result<String, AppStorageError> {
    times
        .iter()
        .map(|time| timing::next(&daily(time, tz), last.max(now)))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .min()
        .ok_or_else(timing::invalid)
}

pub(super) fn preparation(due: &str, last: &str, lead: i64) -> Result<String, AppStorageError> {
    Ok(offset(due, Duration::minutes(-lead))?.max(last.to_owned()))
}
