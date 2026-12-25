//! Post-commit cleanup debt of removed conversations. Archive debt is finished
//! after the commit or later: at startup, before new work or a decision, and before
//! a deletion/archive. Deletion debt is finished by the purge worker.
use super::super::{
    AppApplication, AppAssetCommand, AppMemoryCommand, GatewayApplicationError, app_error, canon,
    canon_queue, storage::AppStorageError,
};
use super::{identity, purge};
use rusqlite::OptionalExtension;
use std::{collections::BTreeSet, sync::Arc};
use tokio_util::sync::CancellationToken;

const PAGE_SIZE: usize = 100;

#[derive(Debug, thiserror::Error)]
#[error("session cleanup failures: {0:?}")]
struct CleanupFailures(Vec<(String, GatewayApplicationError)>);

/// Takes the lock and finishes the debt, for a caller whose own work is already committed.
pub(in crate::gateway::application) async fn complete_logged(
    app: &AppApplication,
    session_id: String,
) {
    let guard = app.session_cleanup_locks.acquire(session_id.clone()).await;
    complete_locked_logged(app, session_id, &guard).await;
}

/// Finishes archive debt only: the chat may be in use again, and a delete
/// receipt left under its id is not run.
pub(in crate::gateway::application) async fn complete_archive(
    app: &AppApplication,
    session_id: String,
) -> Result<(), GatewayApplicationError> {
    // Without a receipt, do not wait behind whoever holds the lock.
    if !archive_pending(app, session_id.clone()).await? {
        return Ok(());
    }
    let guard = app.session_cleanup_locks.acquire(session_id.clone()).await;
    if !archive_pending(app, session_id.clone()).await? {
        return Ok(());
    }
    complete_locked(app, session_id, &guard).await
}

async fn archive_pending(
    app: &AppApplication,
    session_id: String,
) -> Result<bool, GatewayApplicationError> {
    app.storage
        .read(move |db| {
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM app_session_delete_cleanups \
                 WHERE session_id=?1 AND kind='archive')",
                [session_id],
                |row| row.get(0),
            )
            .map_err(AppStorageError::sqlite)
        })
        .await
        .map_err(app_error)
}

pub(in crate::gateway::application) async fn complete_archive_logged(
    app: &AppApplication,
    session_id: String,
) {
    if let Err(error) = complete_archive(app, session_id.clone()).await {
        log_left(&session_id, &error);
    }
}

pub(super) fn log_left(session_id: &str, error: &GatewayApplicationError) {
    tracing::warn!(session = %session_id, ?error, "Cleanup of a conversation is left for later");
}

pub(super) async fn complete_locked_logged(
    app: &AppApplication,
    session_id: String,
    guard: &super::super::keyed_locks::KeyedGuard,
) {
    if let Err(error) = complete_locked(app, session_id.clone(), guard).await {
        log_left(&session_id, &error);
    }
}

/// Permanent deletion keeps this same lock from its commit through cleanup.
pub(super) async fn complete_locked(
    app: &AppApplication,
    session_id: String,
    _guard: &super::super::keyed_locks::KeyedGuard,
) -> Result<(), GatewayApplicationError> {
    let id = session_id.clone();
    let record = app
        .storage
        .read(move |db| {
            db.query_row(
                "SELECT kind,session_hint,generation FROM app_session_delete_cleanups \
                 WHERE session_id=?1",
                [id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                },
            )
            .optional()
            .map_err(AppStorageError::sqlite)
        })
        .await
        .map_err(app_error)?;
    let Some((kind, hint, generation)) = record else {
        return Ok(());
    };
    let results = match (kind.as_str(), hint) {
        // Older versions recorded archive debt without a hint; there is nothing to do.
        ("archive", None) => return clear_record(app, session_id, kind, generation).await,
        ("archive", Some(hint)) => archive_steps(app, session_id.clone(), hint).await,
        ("delete", Some(hint)) => deletion_steps(app, session_id.clone(), hint).await?,
        _ => return Err(GatewayApplicationError::internal()),
    };
    // The purge worker finishes a deletion and clears its receipt.
    let purged_later = kind == "delete";
    if purged_later {
        app.purge_worker.wake();
    }
    // No cleanup result controls whether a later step runs. Keep the durable
    // hint until every store has acknowledged cleanup, including on replay.
    let mut failures = Vec::new();
    for (step, result) in results {
        if let Err(error) = result {
            eprintln!("[session-cleanup] session={session_id} step={step} failed: {error:?}");
            failures.push((step.to_owned(), error));
        }
    }
    combine_failures(failures)?;
    if purged_later {
        return Ok(());
    }
    clear_record(app, session_id, kind, generation).await
}

/// The steps of a pending deletion. A chat created again under its id is not
/// deleted: only its own archive closes anything.
async fn deletion_steps(
    app: &AppApplication,
    session_id: String,
    hint: String,
) -> Result<Vec<(&'static str, Result<(), GatewayApplicationError>)>, GatewayApplicationError> {
    let sessions = BTreeSet::from([hint.clone()]);
    if !purge::owned(app, session_id.clone(), sessions).await? {
        return Ok(delete_steps(app, session_id, hint).await);
    }
    Ok(if chat_archived(app, session_id.clone()).await? {
        archive_steps(app, session_id, hint).await
    } else {
        Vec::new()
    })
}

fn combine_failures(
    failures: Vec<(String, GatewayApplicationError)>,
) -> Result<(), GatewayApplicationError> {
    if let Some((_, first)) = failures.first() {
        // Preserve the first failure's HTTP mapping; attach every cause for logs.
        let mut error = first.clone();
        let (GatewayApplicationError::Public { source, .. }
        | GatewayApplicationError::Internal { source }) = &mut error;
        *source = Some(Arc::new(CleanupFailures(failures)));
        return Err(error);
    }
    Ok(())
}

/// A project delete answers without waiting for any purge: each chat's standing
/// permissions end here, and the worker closes its owners and finishes its
/// cleanup.
pub(in crate::gateway::application) async fn hand_to_purge(
    app: &AppApplication,
    sessions: Vec<String>,
) {
    for session in sessions {
        // Canon keeps its own receipt. A failure does not skip a later chat.
        if let Err(error) =
            canon_queue::complete_delete(app, format!("session-delete:{session}")).await
        {
            log_left(&session, &error);
        }
        if let Err(error) = close_receipt(app, session.clone()).await {
            log_left(&session, &error);
        }
    }
    app.purge_worker.wake();
}

/// [`close_deleted`] for the hint in the chat's delete receipt.
async fn close_receipt(
    app: &AppApplication,
    session_id: String,
) -> Result<(), GatewayApplicationError> {
    let hint = app
        .storage
        .read(move |db| {
            db.query_row(
                "SELECT session_hint FROM app_session_delete_cleanups WHERE session_id=?1",
                [session_id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .map_err(AppStorageError::sqlite)
        })
        .await
        .map_err(app_error)?;
    match hint.flatten() {
        Some(hint) => close_deleted(app, hint).await,
        None => Ok(()),
    }
}

/// Ends what a deleted chat under `hint` was still allowed or asked.
pub(in crate::gateway::application) async fn close_deleted(
    app: &AppApplication,
    hint: String,
) -> Result<(), GatewayApplicationError> {
    if deletion_pending(app, hint.clone()).await? {
        app.dependencies
            .authority_handoff
            .close_self_session(hint, "session_permanently_deleted".into())
            .await?;
    }
    Ok(())
}

pub(in crate::gateway::application) async fn chat_archived(
    app: &AppApplication,
    session_id: String,
) -> Result<bool, GatewayApplicationError> {
    app.storage
        .read(move |db| {
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM chats WHERE id=?1 AND archived=1)",
                [session_id],
                |row| row.get(0),
            )
            .map_err(AppStorageError::sqlite)
        })
        .await
        .map_err(app_error)
}

pub(in crate::gateway::application) async fn deletion_pending(
    app: &AppApplication,
    hint: String,
) -> Result<bool, GatewayApplicationError> {
    app.storage
        .read(move |db| {
            let receipt: bool = db
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM app_session_delete_cleanups \
                     WHERE kind='delete' AND session_hint=?1)",
                    [&hint],
                    |row| row.get(0),
                )
                .map_err(AppStorageError::sqlite)?;
            // A chat created again under the old id decides its own approvals.
            Ok(receipt && identity::resolve_owner(db, &hint)?.is_none())
        })
        .await
        .map_err(app_error)
}

async fn archive_steps(
    app: &AppApplication,
    session_id: String,
    hint: String,
) -> Vec<(&'static str, Result<(), GatewayApplicationError>)> {
    let approvals = app
        .dependencies
        .authority_handoff
        .close_self_session(hint.clone(), "session_archived".into())
        .await;
    // A reopened chat has not ended.
    let memory = match chat_archived(app, session_id).await {
        Ok(true) => app
            .memory_owned(
                AppMemoryCommand::EndSession { session_id: hint },
                CancellationToken::new(),
            )
            .await
            .map(|_| ()),
        other => other.map(|_| ()),
    };
    vec![("approvals", approvals), ("memory", memory)]
}

pub(super) async fn delete_steps(
    app: &AppApplication,
    session_id: String,
    hint: String,
) -> Vec<(&'static str, Result<(), GatewayApplicationError>)> {
    let approvals = app
        .dependencies
        .authority_handoff
        .close_self_session(hint.clone(), "session_permanently_deleted".into())
        .await;
    let memory = app
        .memory_owned(
            AppMemoryCommand::EndSession {
                session_id: hint.clone(),
            },
            CancellationToken::new(),
        )
        .await
        .map(|_| ());
    vec![
        ("approvals", approvals),
        ("memory", memory),
        (
            "outputs",
            app.collect_session_outputs(session_id.clone(), hint.clone())
                .await,
        ),
        (
            "context",
            app.dependencies
                .authority_handoff
                .delete_session_context(hint)
                .await,
        ),
        ("files", {
            let _files = app.canon_file_lifetimes.lock().await;
            canon::files::sweep(app, false).await
        }),
        (
            "assets",
            app.assets_owned(AppAssetCommand::Sweep).await.map(|_| ()),
        ),
    ]
}

pub(super) async fn clear_record(
    app: &AppApplication,
    session_id: String,
    kind: String,
    generation: i64,
) -> Result<(), GatewayApplicationError> {
    let id = session_id.clone();
    let result = app
        .storage
        .execute(move |db| clear_record_in(db, &id, &kind, generation))
        .await
        .map_err(app_error)
        .and_then(|cleared| {
            if cleared == 0 {
                // The newer record still needs its own cleanup, under this lock.
                Err(GatewayApplicationError::internal())
            } else {
                Ok(())
            }
        });
    if let Err(error) = &result {
        eprintln!("[session-cleanup] session={session_id} clearing record failed: {error:?}");
    }
    result
}

pub(in crate::gateway::application) async fn replay(app: &AppApplication) {
    let mut after = String::new();
    loop {
        let cursor = after.clone();
        let page = app.storage.read(move |db| {
            let mut query = db.prepare(
                "SELECT session_id FROM app_session_delete_cleanups WHERE kind='archive' AND session_id>?1 ORDER BY session_id LIMIT ?2",
            ).map_err(AppStorageError::sqlite)?;
            query.query_map(rusqlite::params![cursor, PAGE_SIZE], |row| row.get::<_, String>(0))
                .map_err(AppStorageError::sqlite)?
                .collect::<Result<Vec<_>, _>>().map_err(AppStorageError::sqlite)
        }).await;
        let page = match page {
            Ok(page) => page,
            Err(error) => {
                eprintln!("[session-cleanup] loading records failed: {error:?}");
                return;
            }
        };
        let full = page.len() == PAGE_SIZE;
        for id in page {
            after = id.clone();
            if let Err(error) = complete_archive(app, id.clone()).await {
                eprintln!("[session-cleanup] session={id} replay failed: {error:?}");
            }
        }
        if !full {
            return;
        }
    }
}

// A project delete can replace debt without taking this session lock, even
// with the same kind when a client has recreated a chat with its old ID.
pub(in crate::gateway::application) fn clear_record_in(
    db: &rusqlite::Connection,
    id: &str,
    kind: &str,
    generation: i64,
) -> Result<usize, AppStorageError> {
    db.execute(
        "DELETE FROM app_session_delete_cleanups WHERE session_id=?1 AND kind=?2 AND generation=?3",
        rusqlite::params![id, kind, generation],
    )
    .map_err(AppStorageError::sqlite)
}

pub(in crate::gateway::application) fn record_archive(
    db: &rusqlite::Connection,
    session: &str,
    hint: &str,
) -> Result<(), AppStorageError> {
    db.execute(
        "INSERT INTO app_session_delete_cleanups(session_id,kind,session_hint) VALUES(?1,'archive',?2) \
         ON CONFLICT(session_id) DO UPDATE SET session_hint=excluded.session_hint, \
         generation=app_session_delete_cleanups.generation+1 \
         WHERE app_session_delete_cleanups.kind='archive'",
        rusqlite::params![session, hint],
    )
    .map_err(AppStorageError::sqlite)?;
    Ok(())
}

/// Records the debt of a permanent deletion while the chat's rows still exist.
pub(in crate::gateway::application) fn record_delete(
    db: &rusqlite::Connection,
    session: &str,
    hint: &str,
) -> Result<(), AppStorageError> {
    let turns: String = db
        .query_row(
            "SELECT json_group_array(id) FROM turns WHERE chat_id=?1",
            [session],
            |row| row.get(0),
        )
        .map_err(AppStorageError::sqlite)?;
    // Posted outside any turn: an archive of General leaves these under 'general'.
    let messages: String = db
        .query_row(
            "SELECT json_group_array(m.id) FROM app_message_owners o CROSS JOIN messages m \
             WHERE o.chat_id=?1 AND m.chat_id=o.source_chat_id \
             AND m.rowid BETWEEN o.first_rowid AND o.last_rowid AND m.turn_id IS NULL",
            [session],
            |row| row.get(0),
        )
        .map_err(AppStorageError::sqlite)?;
    // A cache built from the project's chats; it is rebuilt on demand.
    db.execute(
        "DELETE FROM project_dashboard_briefing_cache \
         WHERE project_id=(SELECT project_id FROM chats WHERE id=?1)",
        [session],
    )
    .map_err(AppStorageError::sqlite)?;
    db.execute(
        "INSERT INTO app_session_delete_cleanups(\
         session_id,kind,session_hint,turns_json,messages_json) VALUES(?1,'delete',?2,?3,?4) \
         ON CONFLICT(session_id) DO UPDATE SET kind='delete',session_hint=excluded.session_hint, \
         turns_json=(SELECT json_group_array(value) FROM ( \
           SELECT value FROM json_each(COALESCE(app_session_delete_cleanups.turns_json,'[]')) \
           UNION SELECT value FROM json_each(?3))), \
         messages_json=(SELECT json_group_array(value) FROM ( \
           SELECT value FROM json_each(COALESCE(app_session_delete_cleanups.messages_json,'[]')) \
           UNION SELECT value FROM json_each(?4))), purged_at=NULL, \
         generation=app_session_delete_cleanups.generation+1",
        rusqlite::params![session, hint, turns, messages],
    )
    .map_err(AppStorageError::sqlite)?;
    Ok(())
}
