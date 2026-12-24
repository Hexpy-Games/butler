//! Finishes permanent deletions from their durable receipts: removes what the
//! deleted chat left behind, then clears the receipt. Every step repeats safely.
mod app_rows;

use std::{collections::BTreeSet, time::Duration};

use parking_lot::Mutex;
use rusqlite::{OptionalExtension, params};
use tokio::{sync::Notify, task::JoinHandle};
use tokio_util::sync::CancellationToken;

use super::{cleanup, identity};
use crate::gateway::{
    AppPurgeKeys, GatewayApplicationError,
    application::{AppApplication, app_error, storage::AppStorageError},
};

const PAGE_SIZE: usize = 100;
/// Waits between attempts while a deletion is unfinished; the last one repeats.
const RETRY_DELAYS: [Duration; 4] = [
    Duration::from_secs(2),
    Duration::from_secs(30),
    Duration::from_mins(5),
    Duration::from_mins(30),
];

/// Owns the one background task that purges deleted chats.
#[derive(Default)]
pub(in crate::gateway::application) struct PurgeWorker {
    wake: Notify,
    cancel: CancellationToken,
    tasks: Mutex<Vec<JoinHandle<()>>>,
}

impl PurgeWorker {
    /// Starts the task once, and wakes it for the receipts left before this start.
    pub(in crate::gateway::application) fn start(&self, app: AppApplication) {
        let mut tasks = self.tasks.lock();
        if tasks.is_empty() {
            tasks.push(tokio::spawn(run(app)));
            self.wake();
        }
    }

    pub(super) fn wake(&self) {
        self.wake.notify_one();
    }

    /// Stops between batches and waits for the task to end.
    pub(in crate::gateway::application) async fn close(&self) {
        self.cancel.cancel();
        let tasks = std::mem::take(&mut *self.tasks.lock());
        for task in tasks {
            let _ = task.await;
        }
    }
}

async fn run(app: AppApplication) {
    let worker = app.purge_worker.clone();
    let mut attempt = 0;
    let mut retry: Option<Duration> = None;
    loop {
        tokio::select! {
            () = worker.cancel.cancelled() => return,
            () = worker.wake.notified() => attempt = 0,
            () = tokio::time::sleep(retry.unwrap_or_default()), if retry.is_some() => {}
        }
        retry = if pass(&app, &worker.cancel).await {
            None
        } else {
            let delay = RETRY_DELAYS[attempt.min(RETRY_DELAYS.len() - 1)];
            attempt += 1;
            Some(delay)
        };
    }
}

/// Visits every delete receipt once. False while any of them is left.
async fn pass(app: &AppApplication, cancel: &CancellationToken) -> bool {
    let mut after = String::new();
    let mut finished = true;
    loop {
        let cursor = after.clone();
        let page = app.storage.read(move |db| receipt_page(db, &cursor)).await;
        let page = match page {
            Ok(page) => page,
            Err(error) => {
                tracing::warn!(error = error.code(), "Delete receipts were not read");
                return false;
            }
        };
        let full = page.len() == PAGE_SIZE;
        close_owners(app, &page, cancel).await;
        for id in page {
            if cancel.is_cancelled() {
                return finished;
            }
            after.clone_from(&id);
            let _guard = app.session_cleanup_locks.acquire(id.clone()).await;
            if let Err((step, error)) = purge_one(app, &id, cancel).await {
                tracing::warn!(
                    session = %id, step, %error,
                    "Purge of a deleted conversation is left for later"
                );
                finished = false;
            }
        }
        if !full {
            return finished;
        }
    }
}

/// Closes the approvals and jobs of every chat of a page before the first long
/// purge starts. A chat that fails here is reported by its purge.
async fn close_owners(app: &AppApplication, page: &[String], cancel: &CancellationToken) {
    for id in page {
        if cancel.is_cancelled() {
            return;
        }
        let _guard = app.session_cleanup_locks.acquire(id.clone()).await;
        if let Err((step, error)) = run_delete_steps(app, id).await {
            tracing::debug!(session = %id, step, %error, "Owners of a deleted chat are not closed");
        }
    }
}

fn receipt_page(db: &rusqlite::Connection, after: &str) -> Result<Vec<String>, AppStorageError> {
    db.prepare(
        "SELECT session_id FROM app_session_delete_cleanups \
         WHERE kind='delete' AND session_id>?1 ORDER BY session_id LIMIT ?2",
    )
    .map_err(AppStorageError::sqlite)?
    .query_map(params![after, PAGE_SIZE], |row| row.get(0))
    .map_err(AppStorageError::sqlite)?
    .collect::<Result<Vec<_>, _>>()
    .map_err(AppStorageError::sqlite)
}

#[derive(Clone)]
struct Receipt {
    hint: String,
    generation: i64,
    turns_json: Option<String>,
    keys_json: Option<String>,
}

type Failure = (&'static str, GatewayApplicationError);

async fn read_receipt(app: &AppApplication, id: String) -> Result<Option<Receipt>, Failure> {
    app.storage
        .read(move |db| {
            db.query_row(
                "SELECT session_hint,generation,turns_json,keys_json \
                 FROM app_session_delete_cleanups \
                 WHERE session_id=?1 AND kind='delete' AND session_hint IS NOT NULL",
                [id],
                |row| {
                    Ok(Receipt {
                        hint: row.get(0)?,
                        generation: row.get(1)?,
                        turns_json: row.get(2)?,
                        keys_json: row.get(3)?,
                    })
                },
            )
            .optional()
            .map_err(AppStorageError::sqlite)
        })
        .await
        .map_err(|error| ("receipt", app_error(error)))
}

/// The receipt of `id` and the failure its cleanup steps left, if any. `None`
/// when there is no deletion to finish.
async fn run_delete_steps(
    app: &AppApplication,
    id: &str,
) -> Result<Option<(Receipt, Option<Failure>)>, Failure> {
    let Some(receipt) = read_receipt(app, id.to_owned()).await? else {
        return Ok(None);
    };
    // Before any step: nothing of a chat that is in use again may be touched.
    let hint = BTreeSet::from([receipt.hint.clone()]);
    ensure_unowned(app, id.to_owned(), hint).await?;
    let mut cleanup_failure = None;
    for (step, result) in cleanup::delete_steps(app, id.to_owned(), receipt.hint.clone()).await {
        if let Err(error) = result {
            tracing::warn!(session = %id, step, %error, "A cleanup step of a deletion failed");
            cleanup_failure = Some(("cleanup_steps", GatewayApplicationError::internal()));
        }
    }
    Ok(Some((receipt, cleanup_failure)))
}

async fn purge_one(
    app: &AppApplication,
    id: &str,
    cancel: &CancellationToken,
) -> Result<(), Failure> {
    let Some((receipt, cleanup_failure)) = run_delete_steps(app, id).await? else {
        return Ok(());
    };
    tokio::select! {
        () = cancel.cancelled() => Ok(()),
        result = purge_stores(app, id, &receipt, cleanup_failure) => result,
    }
}

async fn purge_stores(
    app: &AppApplication,
    id: &str,
    receipt: &Receipt,
    cleanup_failure: Option<Failure>,
) -> Result<(), Failure> {
    let port = &app.dependencies.conversation_purge;
    let mut keys = port
        .capture(receipt.hint.clone())
        .await
        .map_err(|error| ("capture", error))?;
    let stored = receipt
        .keys_json
        .as_deref()
        .map(serde_json::from_str::<AppPurgeKeys>)
        .transpose()
        .map_err(|error| ("stored_keys", GatewayApplicationError::internal_from(error)))?;
    if let Some(stored) = stored.clone() {
        keys.merge(stored);
    }
    keys.sessions.insert(receipt.hint.clone());
    ensure_unowned(app, id.to_owned(), keys.sessions.clone()).await?;
    if stored.as_ref() != Some(&keys) {
        store_keys(app, id.to_owned(), receipt.generation, &keys).await?;
    }
    let still_in_use = port
        .purge(keys.clone())
        .await
        .map_err(|error| ("stores", error))?;
    let mut turns = keys.turns;
    if let Some(json) = &receipt.turns_json {
        let recorded: BTreeSet<String> = serde_json::from_str(json).map_err(|error| {
            (
                "stored_turns",
                GatewayApplicationError::internal_from(error),
            )
        })?;
        turns.extend(recorded);
    }
    app_rows::purge(
        app,
        id,
        &receipt.hint,
        &keys.sessions,
        turns.into_iter().collect(),
    )
    .await
    .map_err(|error| ("app_rows", error))?;
    if let Some(failure) = cleanup_failure {
        return Err(failure);
    }
    let left = port
        .capture(receipt.hint.clone())
        .await
        .map_err(|error| ("verify", error))?;
    if !(left.turns.is_empty() && left.messages.is_empty() && left.conversations.is_empty()) {
        return Err(("verify", GatewayApplicationError::internal()));
    }
    port.empty_logs()
        .await
        .map_err(|error| ("empty_logs", error))?;
    app_rows::empty_wal(app)
        .await
        .map_err(|error| ("empty_logs", error))?;
    if still_in_use {
        return Err((
            "in_use",
            GatewayApplicationError::public(409, "purge_still_in_use", "Still in use."),
        ));
    }
    cleanup::clear_record(app, id.to_owned(), "delete".to_owned(), receipt.generation)
        .await
        .map_err(|error| ("receipt_clear", error))
}

/// Refuses to purge anything while a living chat has this id or owns a session.
async fn ensure_unowned(
    app: &AppApplication,
    id: String,
    sessions: BTreeSet<String>,
) -> Result<(), Failure> {
    let owned = owned(app, id, sessions)
        .await
        .map_err(|error| ("ownership", error))?;
    if owned {
        return Err((
            "ownership",
            GatewayApplicationError::public(409, "purge_identity_owned", "Still owned."),
        ));
    }
    Ok(())
}

/// Whether a living chat has this id or owns one of the sessions.
pub(super) async fn owned(
    app: &AppApplication,
    id: String,
    sessions: BTreeSet<String>,
) -> Result<bool, GatewayApplicationError> {
    app.storage
        .read(move |db| {
            let exists: bool = db
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM chats WHERE id=?1)",
                    [id],
                    |row| row.get(0),
                )
                .map_err(AppStorageError::sqlite)?;
            if exists {
                return Ok(true);
            }
            for session in &sessions {
                if identity::resolve_owner(db, session)?.is_some() {
                    return Ok(true);
                }
            }
            Ok(false)
        })
        .await
        .map_err(app_error)
}

async fn store_keys(
    app: &AppApplication,
    id: String,
    generation: i64,
    keys: &AppPurgeKeys,
) -> Result<(), Failure> {
    let json = serde_json::to_string(keys)
        .map_err(|error| ("store_keys", GatewayApplicationError::internal_from(error)))?;
    let changed = app
        .storage
        .execute(move |db| {
            db.execute(
                "UPDATE app_session_delete_cleanups SET keys_json=?1 \
                 WHERE session_id=?2 AND kind='delete' AND generation=?3",
                params![json, id, generation],
            )
            .map_err(AppStorageError::sqlite)
        })
        .await
        .map_err(|error| ("store_keys", app_error(error)))?;
    if changed == 0 {
        return Err(("store_keys", GatewayApplicationError::internal()));
    }
    Ok(())
}
