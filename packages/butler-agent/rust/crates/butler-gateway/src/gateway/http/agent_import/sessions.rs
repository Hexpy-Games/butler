mod read;
mod run;

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use axum::{
    body::Body,
    http::{Method, Request, StatusCode},
    response::Response,
};
use butler_platform::agent_homes::Agent;
use serde_json::{Value, json};
use tokio::sync::{Mutex, MutexGuard, oneshot};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

use super::{
    APP_PROTOCOL_VERSION, ApiEnvelope, HttpError, HttpState, invalid, read_body_with_limit,
};
use crate::gateway::{AppApplication, GatewayApplicationError, application::SessionImportResult};

const PATH: &str = "/security/agent-import/sessions";
const SOURCE: Agent = Agent::ClaudeCode;

#[derive(Default)]
pub(super) struct Runs {
    active: Mutex<Option<Arc<Run>>>,
    tasks: TaskTracker,
}

struct Run {
    id: String,
    undo: bool,
    done: AtomicUsize,
    total: usize,
    stop: CancellationToken,
}

pub(in crate::gateway::http) async fn close(state: &HttpState) {
    let runs = &state.agent_imports.session_runs;
    {
        let _active = runs.active.lock().await;
        runs.tasks.close();
    }
    runs.tasks.wait().await;
}

pub(super) async fn route(
    state: Arc<HttpState>,
    request: Request<Body>,
) -> Result<Response, HttpError> {
    let app = state
        .application
        .session_import_application()
        .ok_or(HttpError::Internal)?;
    let path = request
        .uri()
        .path()
        .strip_prefix(PATH)
        .unwrap_or("")
        .to_owned();
    let runs = &state.agent_imports.session_runs;
    let data = match (request.method(), path.as_str()) {
        (&Method::GET, "") => {
            let query = super::super::query(request.uri());
            source(query.get("source").map(String::as_str))?;
            let days = match query.get("days").map(String::as_str) {
                Some("30") => 30,
                Some("90") => 90,
                Some("0") => 0,
                _ => return Err(invalid()),
            };
            read::list(&app, days).await?
        }
        (&Method::GET, "/run") => {
            let query = super::super::query(request.uri());
            source(query.get("source").map(String::as_str))?;
            status(&app, runs).await?
        }
        (&Method::POST, "/start") => {
            let body = body(request, 256 * 1024).await?;
            source(body["source"].as_str())?;
            let ids: Vec<String> =
                serde_json::from_value(body["ids"].clone()).map_err(|_| invalid())?;
            if !(1..=5000).contains(&ids.len())
                || !ids.iter().all(|id| {
                    (1..=64).contains(&id.len())
                        && id
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
                })
            {
                return Err(invalid());
            }
            start(&state, app, ids).await?
        }
        (&Method::POST, "/stop") => {
            if let Some(run) = runs.active.lock().await.as_ref() {
                run.stop.cancel();
            }
            json!({})
        }
        (&Method::POST, "/undo") => {
            let body = body(request, super::MAX_BODY_BYTES).await?;
            undo(&state, app, body["run_id"].as_str().ok_or_else(not_found)?).await?
        }
        _ => return Err(HttpError::public(404, "not_found", "Route not found.")),
    };
    super::json(
        StatusCode::OK,
        ApiEnvelope {
            protocol_version: APP_PROTOCOL_VERSION,
            data,
        },
    )
}

async fn body(request: Request<Body>, limit: usize) -> Result<Value, HttpError> {
    let bytes = read_body_with_limit(request.into_body(), limit)
        .await
        .map_err(|error| {
            if matches!(&error, HttpError::PayloadTooLarge) {
                invalid()
            } else {
                error
            }
        })?;
    serde_json::from_slice(&bytes).map_err(|_| invalid())
}

fn source(key: Option<&str>) -> Result<(), HttpError> {
    if key.ok_or_else(invalid)? == SOURCE.key() {
        Ok(())
    } else {
        Err(not_found())
    }
}

fn not_found() -> HttpError {
    HttpError::public(404, "import_not_found", "Import not found.")
}

async fn status(app: &AppApplication, runs: &Runs) -> Result<Value, HttpError> {
    let active = runs.active.lock().await;
    if let Some(run) = active.as_ref() {
        let state = if run.undo { "undoing" } else { "importing" };
        return Ok(json!({
            "state": state, "run_id": run.id, "done": run.done.load(Ordering::Relaxed), "total": run.total,
        }));
    }
    let Some((run_id, result, undoable)) =
        app.latest_session_import_run(SOURCE.key().into()).await?
    else {
        return Ok(json!({"state": "idle"}));
    };
    Ok(json!({"state": "idle", "run_id": run_id, "result": result, "undoable": undoable}))
}

async fn start(
    state: &Arc<HttpState>,
    app: AppApplication,
    ids: Vec<String>,
) -> Result<Value, HttpError> {
    let runs = &state.agent_imports.session_runs;
    let active = idle(state, runs).await?;
    let mut unique = std::collections::HashSet::new();
    let ids: Vec<_> = ids
        .into_iter()
        .filter(|id| unique.insert(id.clone()))
        .collect();
    let run_id = uuid::Uuid::new_v4().to_string();
    let run = Arc::new(Run {
        id: run_id.clone(),
        undo: false,
        done: AtomicUsize::new(0),
        total: ids.len(),
        stop: state.shutdown.child_token(),
    });
    let (send, receive) = oneshot::channel();
    let shutdown = state.shutdown.clone();
    spawn(state, active, run.clone(), async move {
        let started = app
            .start_session_import_run(SOURCE.key().into(), run.id.clone())
            .await;
        let ready = started.is_ok();
        let _ = send.send(started);
        if ready {
            run::import(&app, &run, &shutdown, ids).await?;
        }
        Ok(())
    });
    receive.await.map_err(|_| HttpError::Internal)??;
    Ok(json!({"run_id": run_id}))
}

async fn undo(state: &Arc<HttpState>, app: AppApplication, id: &str) -> Result<Value, HttpError> {
    let runs = &state.agent_imports.session_runs;
    let active = idle(state, runs).await?;
    let Some((run_id, result, true)) = app
        .latest_session_import_run(SOURCE.key().into())
        .await?
        .filter(|(latest, _, _)| latest == id)
    else {
        return Err(not_found());
    };
    let chats = app
        .session_import_chats(SOURCE.key().into(), run_id.clone())
        .await?;
    if chats.is_empty() {
        return Err(not_found());
    }
    let new_projects = match result {
        Some(SessionImportResult::Import(counts)) => counts.new_projects,
        Some(SessionImportResult::Undo { new_projects, .. }) => new_projects,
        None => 0,
    };
    let run = Arc::new(Run {
        id: run_id.clone(),
        undo: true,
        done: AtomicUsize::new(0),
        total: chats.len(),
        stop: state.shutdown.child_token(),
    });
    let shutdown = state.shutdown.clone();
    spawn(state, active, run.clone(), async move {
        run::undo(&app, &run, &shutdown, chats, new_projects).await
    });
    Ok(json!({"run_id": run_id}))
}

async fn idle<'a>(
    state: &HttpState,
    runs: &'a Runs,
) -> Result<MutexGuard<'a, Option<Arc<Run>>>, HttpError> {
    let active = runs.active.lock().await;
    if active.is_some() {
        return Err(HttpError::public(
            409,
            "import_running",
            "An import is running.",
        ));
    }
    if state.shutdown.is_cancelled() {
        return Err(HttpError::public(
            503,
            "service_stopping",
            "Service is stopping.",
        ));
    }
    Ok(active)
}

fn spawn(
    state: &Arc<HttpState>,
    mut active: MutexGuard<'_, Option<Arc<Run>>>,
    run: Arc<Run>,
    work: impl Future<Output = Result<(), GatewayApplicationError>> + Send + 'static,
) {
    *active = Some(run);
    let state = state.clone();
    state.agent_imports.session_runs.tasks.spawn({
        let state = state.clone();
        async move {
            if let Err(error) = work.await {
                warn(&error);
            }
            *state.agent_imports.session_runs.active.lock().await = None;
        }
    });
}

fn warn(error: &GatewayApplicationError) {
    let code = match error {
        GatewayApplicationError::Public { code, .. } => code.as_str(),
        GatewayApplicationError::Internal { .. } => "import_failed",
    };
    tracing::warn!(code, "Session import operation failed");
}

async fn pace(duration: Duration, stop: &CancellationToken) {
    tokio::select! {
        () = stop.cancelled() => {}
        () = tokio::time::sleep(duration * 3) => {}
    }
}
