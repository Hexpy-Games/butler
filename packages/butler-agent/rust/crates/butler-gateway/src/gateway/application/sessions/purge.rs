//! Finishes permanent deletions from their durable receipts: removes what the
//! deleted chat left behind, then clears the receipt. Every step repeats safely.
mod app_rows;
mod live;
mod ownership;
mod receipts;
mod rewrite;

use std::{collections::BTreeSet, time::Duration};

use parking_lot::Mutex;
use rusqlite::{OptionalExtension, params};
use tokio::{sync::Notify, task::JoinHandle};
use tokio_util::sync::CancellationToken;

use super::cleanup;
use crate::gateway::{
    AppPurgeKeys, GatewayApplicationError,
    application::{AppApplication, app_error, storage::AppStorageError},
};
use ownership::{ensure_unowned, owned_by_living_chat};
pub(super) use ownership::{hide_deleted, owned};
pub use receipts::unpurged_deletion;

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

    /// Signals the purge worker to stop.
    pub(in crate::gateway::application) fn stop(&self) {
        self.cancel.cancel();
    }

    /// Stops between batches and waits for the task to end.
    pub(in crate::gateway::application) async fn close(&self) {
        self.stop();
        let tasks = std::mem::take(&mut *self.tasks.lock());
        for task in tasks {
            let _ = task.await;
        }
    }
}

async fn run(app: AppApplication) {
    let worker = app.purge_worker.clone();
    let mut attempt = 0;
    let mut rewrite = false;
    let mut retry: Option<Duration> = None;
    loop {
        tokio::select! {
            () = worker.cancel.cancelled() => return,
            () = worker.wake.notified() => attempt = 0,
            () = tokio::time::sleep(retry.unwrap_or_default()), if retry.is_some() => {}
        }
        let finished = pass(&app, &worker.cancel, &mut rewrite).await;
        if worker.cancel.is_cancelled() {
            return;
        }
        if rewrite {
            rewrite = !rewrite::run(&app, &worker.cancel).await;
        }
        retry = if finished && !rewrite {
            None
        } else {
            let delay = RETRY_DELAYS[attempt.min(RETRY_DELAYS.len() - 1)];
            attempt += 1;
            Some(delay)
        };
    }
}

/// Visits every delete receipt once. False while any of them is left.
async fn pass(app: &AppApplication, cancel: &CancellationToken, rewrite: &mut bool) -> bool {
    let port = &app.dependencies.conversation_purge;
    // Read before the first page: a later deletion voids the report below.
    let epoch = port.deletion_epoch();
    let mut unpurged = false;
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
        let mut purged = Vec::new();
        let mut event_targets = Vec::new();
        for id in page {
            if cancel.is_cancelled() {
                return finished;
            }
            after.clone_from(&id);
            let _guard = app.session_cleanup_locks.acquire(id.clone()).await;
            match purge_one(app, &id, &mut event_targets, cancel).await {
                Ok(generation) => purged.extend(generation.map(|generation| (id, generation))),
                Err((step, error)) => {
                    tracing::warn!(
                        session = %id, step, %error,
                        "Purge of a deleted conversation is left for later"
                    );
                    finished = false;
                    unpurged |= !owned_by_living_chat(&error);
                }
            }
        }
        if !finish_page(app, event_targets, purged, cancel).await {
            finished = false;
            unpurged = true;
        }
        if !full {
            if !unpurged && !cancel.is_cancelled() {
                port.deletions_finished(epoch);
            }
            let copies_dropped = finish_copies(app, cancel, rewrite).await;
            return finished && copies_dropped;
        }
    }
}

/// Erases what the purges of a page left in the App database, also when a purge
/// failed, then marks the purged ones. False when that failed; a cancelled page
/// is not marked.
async fn finish_page(
    app: &AppApplication,
    event_targets: Vec<(String, String)>,
    purged: Vec<(String, i64)>,
    cancel: &CancellationToken,
) -> bool {
    if event_targets.is_empty() {
        return true;
    }
    let result = tokio::select! {
        biased;
        () = cancel.cancelled() => return true,
        result = erase_and_mark(app, event_targets, purged) => result,
    };
    if let Err((step, error)) = &result {
        tracing::warn!(step, %error, "Purge of a deleted conversation is left for later");
    }
    result.is_ok()
}

async fn erase_and_mark(
    app: &AppApplication,
    event_targets: Vec<(String, String)>,
    purged: Vec<(String, i64)>,
) -> Result<(), Failure> {
    app_rows::other_events(app, event_targets)
        .await
        .map_err(|error| ("other_events", error))?;
    app_rows::erase_terms(app)
        .await
        .map_err(|error| ("erase_terms", error))?;
    app_rows::empty_wal(app)
        .await
        .map_err(|error| ("empty_logs", error))?;
    for (id, generation) in purged {
        mark_purged(app, id, generation).await?;
    }
    Ok(())
}

/// Prompt copies made before the last purge go once no running turn uses one; the
/// purged receipts wait for that. False while any of them is left.
async fn finish_copies(
    app: &AppApplication,
    cancel: &CancellationToken,
    rewrite: &mut bool,
) -> bool {
    let result = tokio::select! {
        () = cancel.cancelled() => return true,
        result = drop_copies(app, rewrite) => result,
    };
    if let Err((step, error)) = &result {
        tracing::warn!(step, %error, "Purge of a deleted conversation is left for later");
    }
    result.is_ok()
}

/// Sets `rewrite` when a deletion ends.
async fn drop_copies(app: &AppApplication, rewrite: &mut bool) -> Result<(), Failure> {
    let cut: Option<String> = app
        .storage
        .read(|db| {
            db.query_row(
                "SELECT max(purged_at) FROM app_session_delete_cleanups WHERE kind='delete'",
                [],
                |row| row.get(0),
            )
            .map_err(AppStorageError::sqlite)
        })
        .await
        .map_err(|error| ("copies", app_error(error)))?;
    let Some(cut) = cut else {
        return Ok(());
    };
    let in_use = app
        .dependencies
        .conversation_purge
        .purge_working_copies(cut.clone())
        .await
        .map_err(|error| ("copies", error))?;
    if in_use {
        return Err(("in_use", still_in_use_error()));
    }
    let cleared = app
        .storage
        .execute(move |db| {
            db.execute(
                "DELETE FROM app_session_delete_cleanups WHERE kind='delete' AND purged_at<=?1",
                [cut],
            )
            .map_err(AppStorageError::sqlite)
        })
        .await
        .map_err(|error| ("receipt_clear", app_error(error)))?;
    *rewrite |= cleared != 0;
    Ok(())
}

fn still_in_use_error() -> GatewayApplicationError {
    GatewayApplicationError::public(409, "purge_still_in_use", "Still in use.")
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
         WHERE kind='delete' AND purged_at IS NULL AND session_id>?1 \
         ORDER BY session_id LIMIT ?2",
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
    messages_json: Option<String>,
}

type Failure = (&'static str, GatewayApplicationError);

async fn read_receipt(app: &AppApplication, id: String) -> Result<Option<Receipt>, Failure> {
    app.storage
        .read(move |db| {
            db.query_row(
                "SELECT session_hint,generation,turns_json,keys_json,messages_json \
                 FROM app_session_delete_cleanups \
                 WHERE session_id=?1 AND kind='delete' AND session_hint IS NOT NULL",
                [id],
                |row| {
                    Ok(Receipt {
                        hint: row.get(0)?,
                        generation: row.get(1)?,
                        turns_json: row.get(2)?,
                        keys_json: row.get(3)?,
                        messages_json: row.get(4)?,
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

/// The generation of the receipt that is ready to be marked, if any.
async fn purge_one(
    app: &AppApplication,
    id: &str,
    event_targets: &mut Vec<(String, String)>,
    cancel: &CancellationToken,
) -> Result<Option<i64>, Failure> {
    let Some((receipt, cleanup_failure)) = run_delete_steps(app, id).await? else {
        return Ok(None);
    };
    tokio::select! {
        () = cancel.cancelled() => Ok(None),
        result = purge_stores(app, id, &receipt, event_targets, cleanup_failure) => {
            result.map(|()| Some(receipt.generation))
        }
    }
}

async fn purge_stores(
    app: &AppApplication,
    id: &str,
    receipt: &Receipt,
    event_targets: &mut Vec<(String, String)>,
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
    let purged = port.purge(keys.clone()).await;
    // The App rows go even when a store failed; the first failure is reported.
    let messages = receipt.messages_json.as_deref().unwrap_or("[]");
    event_targets.push((id.to_owned(), messages.to_owned()));
    let rows = app_rows::purge(
        app,
        id,
        &receipt.hint,
        &keys.sessions,
        all_turns(receipt, keys.turns)?,
        messages,
    )
    .await;
    let still_in_use = purged.map_err(|error| ("stores", error))?;
    rows.map_err(|error| ("app_rows", error))?;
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
    if still_in_use {
        return Err(("in_use", still_in_use_error()));
    }
    Ok(())
}

/// The turns the keys and the receipt name.
fn all_turns(receipt: &Receipt, mut turns: BTreeSet<String>) -> Result<Vec<String>, Failure> {
    if let Some(json) = &receipt.turns_json {
        let recorded: BTreeSet<String> = serde_json::from_str(json).map_err(|error| {
            (
                "stored_turns",
                GatewayApplicationError::internal_from(error),
            )
        })?;
        turns.extend(recorded);
    }
    Ok(turns.into_iter().collect())
}

/// Only prompt copies are left of the chat.
async fn mark_purged(app: &AppApplication, id: String, generation: i64) -> Result<(), Failure> {
    let changed = app
        .storage
        .execute(move |db| {
            db.execute(
                "UPDATE app_session_delete_cleanups \
                 SET purged_at=strftime('%Y-%m-%dT%H:%M:%fZ','now') \
                 WHERE session_id=?1 AND kind='delete' AND generation=?2",
                params![id, generation],
            )
            .map_err(AppStorageError::sqlite)
        })
        .await
        .map_err(|error| ("receipt_clear", app_error(error)))?;
    if changed == 0 {
        return Err(("receipt_clear", GatewayApplicationError::internal()));
    }
    Ok(())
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
