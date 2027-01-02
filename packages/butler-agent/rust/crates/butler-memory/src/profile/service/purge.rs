//! Removes what only the messages of a deleted conversation taught the profile.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::Arc;

use butler_platform::sqlite;
use rusqlite::{Connection, TransactionBehavior, params};
use serde_json::Value;

use super::ProfileService;
use crate::profile::contracts::*;
use crate::profile::understanding::StoredUnderstanding;
use crate::profile::{candidates, storage};

const MESSAGE_BATCH: usize = 500;

impl ProfileService {
    /// Deletes the entries and candidates whose whole evidence came from
    /// `messages`, takes their refs off the others, and deletes the coverage
    /// rows of those messages.
    pub async fn purge_messages(&self, messages: BTreeSet<String>) -> ProfileResult<()> {
        let root = self.data_root.clone();
        let written = root.clone();
        let sources = self.canonical_sources.clone();
        let host = Arc::clone(&self.host);
        let found = self
            .run(move || {
                if !storage::database_path(&root).exists() || messages.is_empty() {
                    return Ok(false);
                }
                if remove(&root, &messages)? {
                    let mode = storage::read_consent(&root).mode;
                    if mode != ProfilingMode::Off {
                        let now = host.now_iso();
                        let now_ms = host.now_epoch_millis();
                        candidates::refresh_projection(
                            &root,
                            sources.as_ref(),
                            mode,
                            &now,
                            now_ms,
                        )?;
                    }
                }
                Ok(true)
            })
            .await;
        // Entries may be gone even when the later projection rebuild failed.
        self.coordinator.invalidate_inventory();
        if !found? {
            return Ok(());
        }
        let emptied = sqlite::retry_truncate_wal(|| {
            let root = written.clone();
            self.run(move || {
                let db = storage::open(&root, storage::Access::Write)?;
                sqlite::truncate_wal(&db).map_err(storage::db_error)
            })
        })
        .await?;
        if !emptied {
            tracing::debug!("The profile WAL is left for a later checkpoint");
        }
        Ok(())
    }
}

/// `true` when the projection has to be built again: a stable entry changed, or
/// an earlier attempt removed the projection and did not rebuild it.
fn remove(root: &Path, messages: &BTreeSet<String>) -> ProfileResult<bool> {
    let mut db = storage::open(root, storage::Access::Write)?;
    let mut stale = false;
    sqlite::secure_delete(&mut db, storage::db_error, |db| {
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage::db_error)?;
        let (refs, coverage) = coverage_of(&tx, messages)?;
        let entries = forget_refs(&tx, "stable_profile_entries", &refs)?;
        forget_refs(&tx, "profile_candidates", &refs)?;
        if entries > 0 {
            tx.execute("DELETE FROM runtime_projection", [])
                .map_err(storage::db_error)?;
        }
        for key in coverage {
            tx.execute(
                "DELETE FROM profile_source_coverage WHERE coverage_key=?1",
                [key],
            )
            .map_err(storage::db_error)?;
        }
        let missing: bool = tx
            .query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM runtime_projection) \
                 AND EXISTS(SELECT 1 FROM stable_profile_entries)",
                [],
                |row| row.get(0),
            )
            .map_err(storage::db_error)?;
        tx.commit().map_err(storage::db_error)?;
        stale = entries > 0 || missing;
        Ok::<_, ProfileError>(())
    })?;
    Ok(stale)
}

/// The evidence refs and coverage keys of `messages`.
fn coverage_of(
    db: &Connection,
    messages: &BTreeSet<String>,
) -> ProfileResult<(HashSet<String>, Vec<String>)> {
    let mut statement = db
        .prepare(
            "SELECT evidence_ref,coverage_key FROM profile_source_coverage \
             WHERE message_id IN (SELECT value FROM json_each(?1))",
        )
        .map_err(storage::db_error)?;
    let mut refs = HashSet::new();
    let mut keys = Vec::new();
    let messages: Vec<&String> = messages.iter().collect();
    for batch in messages.chunks(MESSAGE_BATCH) {
        let batch = serde_json::to_string(batch).map_err(storage::json_error)?;
        let rows = statement
            .query_map(params![batch], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(storage::db_error)?;
        for row in rows {
            let (evidence, key) = row.map_err(storage::db_error)?;
            refs.insert(evidence);
            keys.push(key);
        }
    }
    Ok((refs, keys))
}

/// Deletes the rows that rest on `refs` alone and trims the others that list
/// one; the number of rows changed.
fn forget_refs(db: &Connection, table: &str, refs: &HashSet<String>) -> ProfileResult<usize> {
    let rows: Vec<(String, String)> = db
        .prepare(&format!("SELECT id,payload_json FROM {table}"))
        .map_err(storage::db_error)?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(storage::db_error)?
        .collect::<Result<_, _>>()
        .map_err(storage::db_error)?;
    let mut changed = 0;
    for (id, payload) in rows {
        if only_from(&payload, refs) {
            changed += db
                .execute(&format!("DELETE FROM {table} WHERE id=?1"), [id])
                .map_err(storage::db_error)?;
        } else if let Some(payload) = without(&payload, refs)? {
            changed += db
                .execute(
                    &format!("UPDATE {table} SET payload_json=?1 WHERE id=?2"),
                    params![payload, id],
                )
                .map_err(storage::db_error)?;
        }
    }
    Ok(changed)
}

/// The payload without `refs`, every other field as stored; `None` when it
/// lists none of them.
fn without(payload: &str, refs: &HashSet<String>) -> ProfileResult<Option<String>> {
    let Ok(Value::Object(mut stored)) = serde_json::from_str::<Value>(payload) else {
        return Ok(None);
    };
    let mut removed = 0;
    if let Some(Value::Array(listed)) = stored.get_mut("evidence_refs") {
        let before = listed.len();
        listed.retain(|item| item.as_str().is_none_or(|item| !refs.contains(item)));
        removed = before - listed.len();
    }
    let mut timed = false;
    if let Some(Value::Object(times)) = stored.get_mut("evidence_observed_at") {
        let before = times.len();
        times.retain(|item, _| !refs.contains(item));
        timed = before != times.len();
    }
    if removed == 0 && !timed {
        return Ok(None);
    }
    if let Some(count) = stored.get("evidence_count").and_then(Value::as_u64) {
        let count = count.saturating_sub(removed as u64);
        stored.insert("evidence_count".into(), count.into());
    }
    serde_json::to_string(&stored)
        .map(Some)
        .map_err(storage::json_error)
}

/// Whether all the evidence is listed and all of it is in `refs`. A count above
/// the listed refs means some evidence is unknown, so the row stays.
fn only_from(payload: &str, refs: &HashSet<String>) -> bool {
    let Ok(stored) = StoredUnderstanding::parse(payload) else {
        return false;
    };
    let count = stored
        .evidence_count
        .as_ref()
        .and_then(serde_json::Number::as_u64);
    !stored.evidence_refs.is_empty()
        && stored.evidence_refs.iter().all(|item| refs.contains(item))
        && count.is_some_and(|count| count <= stored.evidence_refs.len() as u64)
}
