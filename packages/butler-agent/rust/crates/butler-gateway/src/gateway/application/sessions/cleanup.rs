//! Post-commit cleanup debt of removed conversations, finished after the commit
//! or later: at startup, before new work or a decision, and before a deletion/archive.
use super::super::{
    AppApplication, AppAssetCommand, AppMemoryCommand, GatewayApplicationError, app_error, canon,
    canon_queue, initiated::command_event, storage::AppStorageError,
};
use rusqlite::OptionalExtension;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

const PAGE_SIZE: usize = 100;

#[derive(Debug, thiserror::Error)]
#[error("session cleanup failures: {0:?}")]
struct CleanupFailures(Vec<(String, GatewayApplicationError)>);

async fn complete(app: &AppApplication, session_id: String) -> Result<(), GatewayApplicationError> {
    let guard = app.session_cleanup_locks.acquire(session_id.clone()).await;
    complete_locked(app, session_id, &guard).await
}

/// `complete` for a caller whose own work is already committed.
pub(in crate::gateway::application) async fn complete_logged(
    app: &AppApplication,
    session_id: String,
) {
    let guard = app.session_cleanup_locks.acquire(session_id.clone()).await;
    complete_locked_logged(app, session_id, &guard).await;
}

/// `complete` for a chat that may be in use again: a delete receipt left under
/// its id is not run.
pub(in crate::gateway::application) async fn complete_archive(
    app: &AppApplication,
    session_id: String,
) -> Result<(), GatewayApplicationError> {
    let guard = app.session_cleanup_locks.acquire(session_id.clone()).await;
    let id = session_id.clone();
    let archive: bool = app
        .storage
        .read(move |db| {
            db.query_row(
                "SELECT EXISTS(SELECT 1 FROM app_session_delete_cleanups \
                 WHERE session_id=?1 AND kind='archive')",
                [id],
                |row| row.get(0),
            )
            .map_err(AppStorageError::sqlite)
        })
        .await
        .map_err(app_error)?;
    if !archive {
        return Ok(());
    }
    complete_locked(app, session_id, &guard).await
}

pub(in crate::gateway::application) async fn complete_archive_logged(
    app: &AppApplication,
    session_id: String,
) {
    if let Err(error) = complete_archive(app, session_id.clone()).await {
        log_left(&session_id, &error);
    }
}

fn log_left(session_id: &str, error: &GatewayApplicationError) {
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
        ("delete", Some(hint)) => delete_steps(app, session_id.clone(), hint).await,
        _ => return Err(GatewayApplicationError::internal()),
    };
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
    clear_record(app, session_id, kind, generation).await
}

pub(super) fn combine_failures(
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

pub(in crate::gateway::application) async fn complete_all(
    app: &AppApplication,
    sessions: Vec<String>,
) -> Result<(), GatewayApplicationError> {
    let mut failures = Vec::new();
    let mut cleanup_failures = Vec::new();
    for session in sessions {
        // Each store owns its receipt. Neither failure skips the other store
        // or a later chat; canon errors retain priority in the HTTP mapping.
        if let Err(error) =
            canon_queue::complete_delete(app, format!("session-delete:{session}")).await
        {
            failures.push((format!("canon:{session}"), error));
        }
        if let Err(error) = complete(app, session.clone()).await {
            cleanup_failures.push((format!("cleanup:{session}"), error));
        }
    }
    failures.extend(cleanup_failures);
    combine_failures(failures)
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

async fn delete_steps(
    app: &AppApplication,
    session_id: String,
    hint: String,
) -> Vec<(&'static str, Result<(), GatewayApplicationError>)> {
    vec![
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

async fn clear_record(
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
                "SELECT session_id FROM app_session_delete_cleanups WHERE session_id>?1 ORDER BY session_id LIMIT ?2",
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
            if let Err(error) = complete(app, id.clone()).await {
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
    command_event::withdraw_chat(db, session)
}

pub(in crate::gateway::application) fn record_delete(
    db: &rusqlite::Connection,
    session: &str,
    hint: &str,
) -> Result<(), AppStorageError> {
    db.execute(
        "INSERT INTO app_session_delete_cleanups(session_id,kind,session_hint) VALUES(?1,'delete',?2) \
         ON CONFLICT(session_id) DO UPDATE SET kind='delete',session_hint=excluded.session_hint, \
         generation=app_session_delete_cleanups.generation+1",
        rusqlite::params![session, hint],
    ).map_err(AppStorageError::sqlite)?;
    Ok(())
}
