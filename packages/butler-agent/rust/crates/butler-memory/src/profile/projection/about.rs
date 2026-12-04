//! The "About the user" section: roles, interests and ongoing things from
//! stable entries and onboarding answers, each with the day last mentioned.
use super::super::contracts::about_user_label;
use super::super::storage::StoredEntry;
use super::super::{naming, onboarding};
use crate::lenient::Arg;
use chrono::{DateTime, Utc};
use std::path::Path;

/// Leaves room for the label and the date, so `hints()` never cuts the date.
const SUMMARY_UNITS: usize = super::MAX_HINT_UNITS - 60;

/// (About entries, the rest).
pub(super) fn split(entries: Vec<StoredEntry>) -> (Vec<StoredEntry>, Vec<StoredEntry>) {
    entries
        .into_iter()
        .partition(|e| about_user_label(&e.category, e.understanding.facet_text()).is_some())
}
/// The work and interests the user typed during onboarding.
pub(super) fn stated(data_root: &Path) -> Vec<String> {
    let state = onboarding::read(data_root, "");
    let day = parse(&state.updated_at);
    [
        ("Work (user-stated)", state.fields.work),
        ("Interests (user-stated)", state.fields.interests),
    ]
    .into_iter()
    .filter_map(|(label, value)| line(label, &value?, day))
    .collect()
}
/// Onboarding answers first, then entries, most recently mentioned first.
pub(super) fn lines(stated: Vec<String>, entries: Vec<StoredEntry>) -> Vec<String> {
    let mut mentioned = entries
        .into_iter()
        .filter_map(|entry| {
            let u = &entry.understanding;
            let label = about_user_label(&entry.category, u.facet_text())?;
            let last = u
                .evidence_observed_at
                .values()
                .filter_map(Arg::valid)
                .filter_map(|v| parse(v))
                .max();
            Some((last, line(label, u.summary_text(), last)?))
        })
        .collect::<Vec<_>>();
    mentioned.sort_by_key(|entry| std::cmp::Reverse(entry.0)); // undated last
    stated
        .into_iter()
        .chain(mentioned.into_iter().map(|(_, l)| l))
        .collect()
}
fn line(label: &str, text: &str, last: Option<DateTime<Utc>>) -> Option<String> {
    let text = naming::collapse_js_whitespace(text);
    if text.is_empty() {
        return None;
    }
    let text = naming::bounded(&text, SUMMARY_UNITS);
    Some(match last {
        Some(time) => format!(
            "{label}: {text} (last mentioned {})",
            time.format("%Y-%m-%d")
        ),
        None => format!("{label}: {text}"),
    })
}
fn parse(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|v| v.with_timezone(&Utc))
}
