//! Removes what the requests of a deleted conversation left in the feedback folder.

use std::collections::{BTreeSet, HashSet};

use sha2::{Digest, Sha256};

use crate::cognition::CognitionResult;

use super::{Evidence, FeedbackStore, LessonFile, WorkRecord, scope_key};

/// The work record id of the request message `message_id`.
pub fn work_record_id(message_id: &str) -> String {
    let digest = Sha256::digest(message_id.as_bytes());
    let hex: String = digest
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .concat();
    format!("r-{hex}")
}

/// Drops the work records of `messages`, the lessons that rest on them alone,
/// and what other lessons list from them.
pub fn purge_feedback(store: &FeedbackStore, messages: &BTreeSet<String>) -> CognitionResult<()> {
    purge_work(store, messages)?;
    let records: HashSet<String> = messages.iter().map(|id| work_record_id(id)).collect();
    purge_lessons(store, &records)
}

fn purge_work(store: &FeedbackStore, messages: &BTreeSet<String>) -> CognitionResult<()> {
    for scope in store.list("work")? {
        if scope_key(Some(&scope)).is_none() {
            continue;
        }
        let dir = format!("work/{scope}");
        for month in store.list(&dir)? {
            if !month.ends_with(".jsonl") {
                continue;
            }
            let rel = format!("{dir}/{month}");
            let mut records: Vec<WorkRecord> = store.read_lines(&rel)?;
            let before = records.len();
            records.retain(|record| !messages.contains(&record.request));
            if records.len() == before {
                continue;
            }
            if records.is_empty() {
                store.remove(&rel)?;
            } else {
                store.write_lines(&rel, &records)?;
            }
        }
    }
    Ok(())
}

fn purge_lessons(store: &FeedbackStore, records: &HashSet<String>) -> CognitionResult<()> {
    for name in store.list("lessons")? {
        let rel = format!("lessons/{name}");
        let Some(mut file) = store.read_json::<LessonFile>(&rel)? else {
            continue;
        };
        let mut changed = false;
        file.items.retain_mut(|lesson| {
            let supported = |evidence: &[Evidence]| {
                evidence
                    .iter()
                    .map(|item| item.conversation.as_str())
                    .collect::<HashSet<_>>()
                    .len()
            };
            if !lesson
                .evidence
                .iter()
                .any(|item| records.contains(&item.record))
            {
                return true;
            }
            changed = true;
            let known = supported(&lesson.evidence);
            // Old evidence rows are dropped, so more situations than listed
            // conversations means some support is unknown and the lesson stays.
            if lesson.situations as usize <= known
                && lesson
                    .evidence
                    .iter()
                    .all(|item| records.contains(&item.record))
            {
                return false;
            }
            lesson
                .evidence
                .retain(|item| !records.contains(&item.record));
            let gone = known - supported(&lesson.evidence);
            lesson.situations = lesson
                .situations
                .saturating_sub(u32::try_from(gone).unwrap_or(u32::MAX));
            true
        });
        if changed {
            store.write_json(&rel, &file)?;
        }
    }
    Ok(())
}
