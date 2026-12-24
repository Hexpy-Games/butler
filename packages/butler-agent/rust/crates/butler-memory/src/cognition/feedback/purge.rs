//! Removes what the requests of a deleted conversation left in the feedback folder.

use std::collections::{BTreeSet, HashSet};

use sha2::{Digest, Sha256};

use crate::cognition::CognitionResult;

use super::{FeedbackStore, LessonFile, WorkRecord, scope_key};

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

/// Drops the work records of `messages` and the lessons that rest on them alone.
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
        let before = file.items.len();
        // Old evidence rows are dropped, so more situations than rows means
        // some support is unknown and the lesson stays.
        file.items.retain(|lesson| {
            lesson.evidence.is_empty()
                || lesson.situations as usize > lesson.evidence.len()
                || !lesson
                    .evidence
                    .iter()
                    .all(|item| records.contains(&item.record))
        });
        if file.items.len() != before {
            store.write_json(&rel, &file)?;
        }
    }
    Ok(())
}
