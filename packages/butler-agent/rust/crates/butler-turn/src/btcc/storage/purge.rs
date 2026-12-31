//! Removes what the turn store holds of permanently deleted sessions.
//!
//! Work that a turn of another session also used stays whole; Work that a Canon
//! epic links keeps its plan, progress and results. Work that stays keeps its
//! turn bindings and record calls, which its stage history is read from. Every transaction removes
//! at most 256 rows, and every step repeats safely.
mod copies;
mod rows;
mod turns;
mod works;

use std::collections::BTreeSet;

use butler_platform::fs_space;
use butler_platform::sqlite::{self, retry_truncate_wal, secure_delete, truncate_wal};
use rusqlite::{Connection, Transaction, params_from_iter, types::Value};
use tokio_util::sync::CancellationToken;

use super::{BtccStorage, StorageCode, StorageError, StorageResult};

const PAGE: usize = 256;
const TURN_CHUNK: usize = 64;

/// The identities the turn store still holds of a session tree.
#[derive(Clone, Debug, Default)]
pub struct PurgeCapture {
    /// The session and every child session below it.
    pub sessions: BTreeSet<String>,
    /// Their turns.
    pub turns: BTreeSet<String>,
    /// Stored tool output artifacts of the calls a purge removes.
    pub tool_outputs: BTreeSet<String>,
}

/// Purges deleted sessions from the turn store.
pub struct SqlitePurgeRepository {
    storage: BtccStorage,
}

impl SqlitePurgeRepository {
    /// A repository over the store.
    pub fn new(storage: BtccStorage) -> Self {
        Self { storage }
    }

    /// The session and every child session below it, live or not.
    pub async fn tree(&self, session: String) -> Result<BTreeSet<String>, StorageError> {
        self.storage
            .execute(move |db| session_tree(db, &session))
            .await
    }

    /// The turns of these sessions that wait to run or run, after their session.
    pub async fn live_turns(
        &self,
        sessions: BTreeSet<String>,
    ) -> Result<Vec<(String, String)>, StorageError> {
        let ids = json(&sessions)?;
        self.storage
            .execute(move |db| {
                db.prepare(
                    "SELECT session_id,turn_id FROM btcc_turns \
                     WHERE session_id IN (SELECT value FROM json_each(?1)) \
                     AND semantic_state='admitted'",
                )
                .map_err(StorageError::sqlite)?
                .query_map([ids], |row| Ok((row.get(0)?, row.get(1)?)))
                .map_err(StorageError::sqlite)?
                .collect::<Result<_, _>>()
                .map_err(StorageError::sqlite)
            })
            .await
    }

    /// Reads the identities still stored. Fails while any turn of the tree is live.
    pub async fn capture(&self, session: String) -> Result<PurgeCapture, StorageError> {
        let sessions = self
            .storage
            .execute(move |db| {
                let sessions = session_tree(db, &session)?;
                ensure_idle(db, &json(&sessions)?)?;
                Ok(sessions)
            })
            .await?;
        let ids = json(&sessions)?;
        let mut capture = PurgeCapture {
            sessions,
            ..PurgeCapture::default()
        };
        let mut after = String::new();
        loop {
            let (scope, cursor) = (ids.clone(), after.clone());
            let page = self
                .storage
                .execute(move |db| turns::page(db, &scope, &cursor))
                .await?;
            let Some(last) = page.last() else {
                return Ok(capture);
            };
            after.clone_from(last);
            for chunk in page.chunks(TURN_CHUNK) {
                let (ids, chunk) = (ids.clone(), json(chunk)?);
                let outputs = self
                    .storage
                    .execute(move |db| turns::tool_outputs(db, &ids, &chunk))
                    .await?;
                capture.tool_outputs.extend(outputs);
            }
            capture.turns.extend(page);
        }
    }

    /// Removes the rows of exactly these sessions and turns. A turn that the
    /// store files under another session is left alone.
    pub async fn purge(
        &self,
        sessions: BTreeSet<String>,
        turns: BTreeSet<String>,
    ) -> Result<(), StorageError> {
        let sessions = json(&sessions)?;
        let (ids, named) = (sessions.clone(), json(&turns)?);
        let turns = self
            .storage
            .execute(move |db| {
                ensure_idle(db, &ids)?;
                turns::owned(db, &ids, &named)
            })
            .await?;
        let chunks = turns
            .chunks(TURN_CHUNK)
            .map(json)
            .collect::<StorageResult<Vec<_>>>()?;
        for chunk in &chunks {
            turns::delete_records_of_turns(self, &sessions, chunk).await?;
        }
        works::delete_effects(self, &sessions, &chunks).await?;
        works::delete_works(self, &sessions).await?;
        turns::delete_session_rows(self, &sessions).await?;
        works::delete_delegated_text(self, &sessions).await?;
        for chunk in &chunks {
            turns::delete_turns(self, &sessions, chunk).await?;
        }
        self.empty_wal().await
    }

    /// Rewrites the file once, see [`sqlite::rewrite`]. False when `hold` cannot keep replies waiting.
    pub async fn rewrite<H: Send>(
        &self,
        hold: impl Fn() -> Option<H> + Send,
        stop: &CancellationToken,
    ) -> Result<bool, StorageError> {
        if self
            .storage
            .execute(|db| sqlite::is_rewritten(db).map_err(StorageError::sqlite))
            .await?
        {
            return Ok(true);
        }
        let Some(held) = hold() else {
            return Ok(false);
        };
        let stopped = stop.clone();
        let path = self
            .storage
            .execute(move |db| {
                sqlite::rewrite(
                    db.path().unwrap_or_default(),
                    fs_space::available_bytes,
                    &stopped,
                )
                .map_err(StorageError::sqlite)
            })
            .await?;
        // The first write may copy the log itself: no reply runs until that is over.
        let copied = sqlite::copy_back(path, stop)
            .await
            .map_err(StorageError::sqlite)?;
        drop(held);
        if copied {
            self.empty_wal().await?;
        }
        Ok(true)
    }

    /// Empties the write-ahead log, unless other connections keep reading it.
    pub async fn empty_wal(&self) -> Result<(), StorageError> {
        let emptied = retry_truncate_wal(|| {
            self.storage
                .execute(|db| truncate_wal(db).map_err(StorageError::sqlite))
        })
        .await?;
        if !emptied {
            tracing::debug!("The turn store WAL is left for a later checkpoint");
        }
        Ok(())
    }

    /// Runs one short transaction under `secure_delete`.
    async fn transaction<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Transaction<'_>) -> StorageResult<T> + Send + 'static,
    ) -> StorageResult<T> {
        self.storage
            .execute(move |db| {
                secure_delete(db, StorageError::sqlite, |db| {
                    let tx = db.transaction().map_err(StorageError::sqlite)?;
                    let value = work(&tx)?;
                    tx.commit().map_err(StorageError::sqlite)?;
                    Ok(value)
                })
            })
            .await
    }

    /// Repeats a bounded delete until it finds nothing.
    async fn delete_all(&self, sql: String, values: Vec<String>) -> StorageResult<()> {
        loop {
            let (sql, values) = (sql.clone(), values.clone());
            let changed = self
                .transaction(move |tx| {
                    tx.execute(&sql, params_from_iter(&values))
                        .map_err(StorageError::sqlite)
                })
                .await?;
            if changed == 0 {
                return Ok(());
            }
        }
    }
}

fn json<T: serde::Serialize + ?Sized>(value: &T) -> StorageResult<String> {
    serde_json::to_string(value).map_err(|error| {
        StorageError::new(StorageCode::JsonStringify, error.to_string()).with_source(error)
    })
}

fn texts(db: &Connection, sql: &str, values: &[&str]) -> StorageResult<Vec<String>> {
    let mut statement = db.prepare(sql).map_err(StorageError::sqlite)?;
    let rows = statement
        .query_map(params_from_iter(values), |row| row.get::<_, Value>(0))
        .map_err(StorageError::sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(StorageError::sqlite)?;
    Ok(rows
        .into_iter()
        .filter_map(|value| match value {
            Value::Text(text) => Some(text),
            _ => None,
        })
        .collect())
}

fn session_tree(db: &Connection, session: &str) -> StorageResult<BTreeSet<String>> {
    let tree = texts(
        db,
        "WITH RECURSIVE tree(id) AS (SELECT ?1 UNION \
         SELECT r.child_session_id FROM btcc_session_relations r \
         JOIN tree ON r.parent_session_id=tree.id) SELECT id FROM tree",
        &[session],
    )?;
    Ok(tree.into_iter().collect())
}

fn ensure_idle(db: &Connection, sessions: &str) -> StorageResult<()> {
    let live: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM btcc_turns \
             WHERE session_id IN (SELECT value FROM json_each(?1)) \
             AND semantic_state IN ('admitted','delivery_committed'))",
            [sessions],
            |row| row.get(0),
        )
        .map_err(StorageError::sqlite)?;
    if live {
        return Err(StorageError::new(
            StorageCode::PurgeSessionLive,
            "A turn of the deleted conversation is still live",
        ));
    }
    Ok(())
}
