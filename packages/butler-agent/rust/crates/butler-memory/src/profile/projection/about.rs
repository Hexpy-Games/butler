//! The "About the user" section: roles, interests and ongoing things from
//! stable entries and onboarding answers, each with the day last mentioned.
use super::super::contracts::about_user_label;
use super::super::naming;
use super::super::storage::StoredEntry;
use crate::lenient::{self, Arg, Obj};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::Value;
use std::path::Path;

/// Leaves room for the label and the date, so `hints()` never cuts the date.
const SUMMARY_UNITS: usize = super::MAX_HINT_UNITS - 60;

/// (About entries, the rest).
pub(super) fn split(entries: Vec<StoredEntry>) -> (Vec<StoredEntry>, Vec<StoredEntry>) {
    entries
        .into_iter()
        .partition(|e| about_user_label(&e.category, e.understanding.facet_text()).is_some())
}

/// The answers an earlier first-chat onboarding stored. Nothing writes them
/// now; a field with the wrong type reads as absent.
#[derive(Default, Deserialize)]
#[serde(default)]
struct StoredAnswers {
    #[serde(deserialize_with = "lenient::option")]
    fields: Option<Obj<AnswerFields>>,
    #[serde(deserialize_with = "lenient::option")]
    updated_at: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct AnswerFields {
    #[serde(deserialize_with = "lenient::option")]
    work: Option<String>,
    #[serde(deserialize_with = "lenient::option")]
    interests: Option<String>,
}

/// The work and interests the user typed during onboarding.
pub(super) fn stated(data_root: &Path) -> Vec<String> {
    let Some(stored) = std::fs::read(data_root.join(butler_platform::data_paths::ONBOARDING))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
    else {
        return Vec::new();
    };
    let stored: StoredAnswers = lenient::view(&stored);
    let fields = stored.fields.map(|fields| fields.0).unwrap_or_default();
    let day = stored.updated_at.as_deref().and_then(parse);
    [
        ("Work (user-stated)", fields.work),
        ("Interests (user-stated)", fields.interests),
    ]
    .into_iter()
    .filter_map(|(label, value)| line(label, &naming::bounded(&value?, 1_000), day))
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
