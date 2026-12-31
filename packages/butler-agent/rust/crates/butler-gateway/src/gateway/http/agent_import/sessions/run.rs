use std::{
    collections::{HashMap, HashSet},
    fs::File,
    sync::atomic::Ordering,
    time::Instant,
};

use butler_platform::agent_sessions::{self, SessionFile};
use butler_runtime::agent_import::claude_sessions::Record;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::gateway::{
    AppApplication, AppCreateProjectRequest, AppProjectSource, GatewayApplicationError,
    application::{
        BeginSessionImport, FinishSessionImport, ImportResult, RemoveSessionImport,
        SessionImportResult,
    },
};

use super::{Run, SOURCE, pace, read, warn};

pub(super) async fn import(
    app: &AppApplication,
    run: &Run,
    shutdown: &CancellationToken,
    ids: Vec<String>,
) -> Result<(), GatewayApplicationError> {
    let mut counts = ImportResult::default();
    let result = import_selected(app, run, shutdown, ids, &mut counts).await;
    if !shutdown.is_cancelled() {
        counts.stopped = run.stop.is_cancelled() || result.is_err();
        app.save_session_import_result(run.id.clone(), &SessionImportResult::Import(counts), true)
            .await?;
    }
    result
}

async fn import_selected(
    app: &AppApplication,
    run: &Run,
    shutdown: &CancellationToken,
    ids: Vec<String>,
    counts: &mut ImportResult,
) -> Result<(), GatewayApplicationError> {
    let (mut files, missing, settings) = tokio::task::spawn_blocking(move || {
        let mut ids: HashSet<_> = ids.into_iter().collect();
        let files: Vec<_> = agent_sessions::list()
            .into_iter()
            .filter(|file| ids.remove(&file.id))
            .collect();
        (files, ids, read::settings_counts())
    })
    .await
    .map_err(GatewayApplicationError::internal_from)?;
    if shutdown.is_cancelled() {
        return Ok(());
    }
    (counts.hooks, counts.permission_rules) = settings;
    let known: HashSet<_> = app
        .known_session_import_ids(SOURCE.key().into())
        .await?
        .into_iter()
        .collect();
    for id in &missing {
        if known.contains(id) {
            counts.already_there += 1;
        } else {
            counts.unreadable += 1;
        }
    }
    save(app, run, counts).await?;
    run.done.store(missing.len(), Ordering::Relaxed);
    files.sort_unstable_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.id.cmp(&b.id)));
    let mut projects = HashMap::new();
    for file in files {
        if run.stop.is_cancelled() {
            break;
        }
        if known.contains(&file.id) {
            counts.already_there += 1;
        } else {
            conversation(app, run, shutdown, file, &mut projects, counts).await?;
        }
        if shutdown.is_cancelled() {
            break;
        }
        save(app, run, counts).await?;
        if run.stop.is_cancelled() {
            break;
        }
        run.done.fetch_add(1, Ordering::Relaxed);
    }
    Ok(())
}

async fn conversation(
    app: &AppApplication,
    run: &Run,
    shutdown: &CancellationToken,
    file: SessionFile,
    projects: &mut HashMap<String, Option<String>>,
    counts: &mut ImportResult,
) -> Result<(), GatewayApplicationError> {
    let modified = butler_core::js_date::iso_from_system_time(file.modified);
    let id = file.id.clone();
    let described = tokio::task::spawn_blocking(move || read::describe(&file))
        .await
        .map_err(GatewayApplicationError::internal_from)?;
    if run.stop.is_cancelled() {
        return Ok(());
    }
    let Some((source, len, desc)) = described else {
        counts.unreadable += 1;
        return Ok(());
    };
    let (project_id, created) = match desc.cwd {
        Some(folder) => project(app, projects, folder, &run.stop).await?,
        None => (None, false),
    };
    if created {
        counts.new_projects += 1;
        if !shutdown.is_cancelled() {
            save(app, run, counts).await?;
        }
    }
    if run.stop.is_cancelled() {
        return Ok(());
    }
    let in_project = project_id.is_some();
    let started = Instant::now();
    let chat = app
        .begin_session_import(BeginSessionImport {
            agent: SOURCE.key().into(),
            run_id: run.id.clone(),
            source_session_id: id,
            title: desc.title,
            project_id,
            created_at: desc.first_at.unwrap_or_else(|| modified.clone()),
            updated_at: desc.last_at.unwrap_or(modified),
        })
        .await;
    pace(started.elapsed(), &run.stop).await;
    let chat = match chat {
        Ok(chat) => chat,
        Err(GatewayApplicationError::Public { code, .. }) if code == "project_not_found" => {
            counts.skipped_with_project += 1;
            return Ok(());
        }
        Err(error) => return Err(error),
    };
    let outcome = write_conversation(app, run, &chat, source, len).await;
    if shutdown.is_cancelled() {
        return Ok(());
    }
    match outcome {
        Ok(Outcome::Imported) => {
            counts.imported += 1;
            counts.without_project += usize::from(!in_project);
        }
        Ok(Outcome::Gone) if !run.stop.is_cancelled() => {
            counts.skipped_with_project += usize::from(in_project);
            counts.unreadable += usize::from(!in_project);
        }
        other => {
            app.remove_session_import(chat, shutdown, true).await?;
            if !run.stop.is_cancelled() {
                counts.unreadable += 1;
            }
            other?;
        }
    }
    Ok(())
}

enum Outcome {
    Imported,
    Gone,
    Unreadable,
}

async fn write_conversation(
    app: &AppApplication,
    run: &Run,
    chat: &str,
    file: File,
    len: u64,
) -> Result<Outcome, GatewayApplicationError> {
    if run.stop.is_cancelled() {
        return Ok(Outcome::Unreadable);
    }
    let (sender, mut receiver) = mpsc::channel(1);
    let stop_reading = run.stop.child_token();
    let reader = tokio::task::spawn_blocking({
        let stop = stop_reading.clone();
        move || read::batches(file, len, &stop, &sender)
    });
    let written = write_batches(app, run, chat, &mut receiver).await;
    stop_reading.cancel();
    drop(receiver);
    let record = reader.await;
    if let Some(outcome) = written? {
        return Ok(outcome);
    }
    let Ok(Ok(Record {
        turns: 1..,
        summary,
        ..
    })) = record
    else {
        return Ok(Outcome::Unreadable);
    };
    let (finished, duration) = app
        .finish_session_import(
            FinishSessionImport {
                chat_id: chat.to_owned(),
                summary,
            },
            &run.stop,
        )
        .await?;
    pace(duration, &run.stop).await;
    Ok(if finished {
        Outcome::Imported
    } else {
        Outcome::Gone
    })
}

async fn write_batches(
    app: &AppApplication,
    run: &Run,
    chat: &str,
    receiver: &mut mpsc::Receiver<Vec<butler_turn::conversation::OutsideTurn>>,
) -> Result<Option<Outcome>, GatewayApplicationError> {
    loop {
        let batch = tokio::select! {
            biased;
            () = run.stop.cancelled() => return Ok(Some(Outcome::Unreadable)),
            batch = receiver.recv() => batch,
        };
        let Some(batch) = batch else {
            return Ok(None);
        };
        let (written, duration) = app
            .append_session_import(chat.to_owned(), batch, &run.stop)
            .await?;
        pace(duration, &run.stop).await;
        match written {
            Ok(true) => {}
            Ok(false) => return Ok(Some(Outcome::Gone)),
            Err(error) => {
                warn(&error);
                // The reader is dropped and the pending chat is removed by the caller.
                return Ok(Some(Outcome::Unreadable));
            }
        }
    }
}

async fn project(
    app: &AppApplication,
    projects: &mut HashMap<String, Option<String>>,
    folder: String,
    stop: &CancellationToken,
) -> Result<(Option<String>, bool), GatewayApplicationError> {
    if let Some(id) = projects.get(&folder) {
        return Ok((id.clone(), false));
    }
    let Some((path, existing)) = app.session_import_project(folder.clone()).await? else {
        projects.insert(folder, None);
        return Ok((None, false));
    };
    if let Some(id) = projects.get(&path) {
        let id = id.clone();
        projects.insert(folder, id.clone());
        return Ok((id, false));
    }
    let (id, created) = if let Some(id) = existing {
        (Some(id), false)
    } else if stop.is_cancelled() {
        (None, false)
    } else {
        match app
            .create_project_owned(AppCreateProjectRequest {
                source: AppProjectSource::AdminPath,
                display_name: None,
                folder_selection_token: None,
                workspace_path: Some(path.clone()),
            })
            .await
        {
            Ok(created) => (Some(created.project.id), true),
            Err(GatewayApplicationError::Public {
                status: 400..=499, ..
            }) => (None, false),
            Err(error) => return Err(error),
        }
    };
    projects.insert(path, id.clone());
    projects.insert(folder, id.clone());
    Ok((id, created))
}

async fn save(
    app: &AppApplication,
    run: &Run,
    counts: &ImportResult,
) -> Result<(), GatewayApplicationError> {
    app.save_session_import_result(
        run.id.clone(),
        &SessionImportResult::Import(counts.clone()),
        false,
    )
    .await
}

pub(super) async fn undo(
    app: &AppApplication,
    run: &Run,
    shutdown: &CancellationToken,
    chats: Vec<String>,
    new_projects: usize,
) -> Result<(), GatewayApplicationError> {
    let mut removed = 0;
    let mut kept = 0;
    for chat in chats {
        if run.stop.is_cancelled() {
            return Ok(());
        }
        match app.remove_session_import(chat, shutdown, true).await? {
            RemoveSessionImport::Removed => removed += 1,
            RemoveSessionImport::Continued => kept += 1,
            RemoveSessionImport::Gone => {}
        }
        run.done.fetch_add(1, Ordering::Relaxed);
    }
    if !shutdown.is_cancelled() {
        let result = SessionImportResult::Undo {
            removed,
            kept,
            new_projects,
        };
        app.save_session_import_result(run.id.clone(), &result, true)
            .await?;
    }
    Ok(())
}
