//! Removes what only the messages of a deleted conversation taught the profile.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::Arc;

use butler_platform::sqlite;
use rusqlite::{Connection, TransactionBehavior, params};

use super::ProfileService;
use crate::profile::contracts::*;
use crate::profile::understanding::StoredUnderstanding;
use crate::profile::{candidates, storage};

const MESSAGE_BATCH: usize = 500;

impl ProfileService {
    /// Deletes the entries and candidates whose whole evidence came from
    /// `messages`, and the coverage rows of those messages.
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
            .await?;
        if !found {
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

/// `true` when an entry was deleted, and the projection with it.
fn remove(root: &Path, messages: &BTreeSet<String>) -> ProfileResult<bool> {
    let mut db = storage::open(root, storage::Access::Write)?;
    let mut removed = false;
    sqlite::secure_delete(&mut db, storage::db_error, |db| {
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage::db_error)?;
        let (refs, coverage) = coverage_of(&tx, messages)?;
        let entries = delete_backed_by(&tx, "stable_profile_entries", &refs)?;
        delete_backed_by(&tx, "profile_candidates", &refs)?;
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
        tx.commit().map_err(storage::db_error)?;
        removed = entries > 0;
        Ok::<_, ProfileError>(())
    })?;
    Ok(removed)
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

fn delete_backed_by(db: &Connection, table: &str, refs: &HashSet<String>) -> ProfileResult<usize> {
    let rows: Vec<(String, String)> = db
        .prepare(&format!("SELECT id,payload_json FROM {table}"))
        .map_err(storage::db_error)?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(storage::db_error)?
        .collect::<Result<_, _>>()
        .map_err(storage::db_error)?;
    let mut deleted = 0;
    for (id, payload) in rows {
        if only_from(&payload, refs) {
            deleted += db
                .execute(&format!("DELETE FROM {table} WHERE id=?1"), [id])
                .map_err(storage::db_error)?;
        }
    }
    Ok(deleted)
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
