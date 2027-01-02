//! App project creation and listing on the existing App SQLite and folder owners.

mod contracts;
mod dashboard;
pub(super) mod folder;
mod git;
mod mutations;
mod owner;
pub(super) mod rows;
pub(super) mod token;
pub(super) mod workspace_folder;

use crate::gateway::application::storage::AppStorageCode;
pub(crate) use contracts::AppProjectSummary;
pub use contracts::{
    AppCreateProjectRequest, AppCreateProjectResult, AppProjectGit, AppProjectList,
    AppProjectSource,
};
pub(super) use dashboard::ProjectDashboardBriefingOwner;
pub use dashboard::{
    AppProjectDashboardActionProgress, AppProjectDashboardBriefingPort,
    AppProjectDashboardBriefingPrompt, AppProjectDashboardBriefingRequest,
    AppProjectDashboardCheckpoint, AppProjectDashboardDisposition, AppProjectDashboardHistory,
    AppProjectDashboardLedgerError, AppProjectDashboardLedgerEvent,
    AppProjectDashboardLedgerFuture, AppProjectDashboardLedgerHistory,
    AppProjectDashboardLedgerPort, AppProjectDashboardLedgerRecord, AppProjectDashboardManagedPlan,
    AppProjectDashboardManagedWork, AppProjectDashboardPageQuery, AppProjectDashboardPinRef,
    AppProjectDashboardPreferencesUpdate, AppProjectDashboardRecordsQuery,
    AppProjectDashboardReview, AppProjectDashboardSnapshot, AppProjectDashboardSource,
    AppProjectDashboardSourceQuery, AppProjectDashboardStatisticsQuery, AppProjectDashboardWork,
    AppProjectDashboardWorkHistoryEntry,
};
pub use mutations::{AppProjectActionResult, AppProjectUpdate};
pub(super) use owner::ProjectCreationOwner;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;

use super::{AppApplication, AppSessionSummary, AppStorageError, app_error};
use crate::gateway::application::AppIdentityClock;
use crate::gateway::{AppEventEnvelope, GatewayApplicationError};

pub(super) use folder::ScratchFolder;

pub(super) fn validate_branch_name(value: &str) -> Result<String, GatewayApplicationError> {
    folder::validate_name(Some(value))
}

pub(super) fn prepare_branch_scratch(
    root: &Path,
    name: &str,
) -> Result<ScratchFolder, GatewayApplicationError> {
    folder::create_scratch(root, name)
}

pub(super) fn rollback_branch_scratch(root: &Path, scratch: &ScratchFolder) {
    folder::rollback(root, scratch);
}

pub(super) fn insert_branch_project(
    db: &Connection,
    clock: &dyn AppIdentityClock,
    workspace: &Path,
    name: &str,
) -> Result<AppProjectSummary, AppStorageError> {
    rows::insert_scratch(db, clock, workspace, name)
}

pub(super) fn branch_project_created_event(
    db: &Connection,
    clock: &dyn AppIdentityClock,
    project: &AppProjectSummary,
) -> Result<AppEventEnvelope, AppStorageError> {
    rows::append_created_unpublished(db, clock, project)
}

/// The effective folder for creation, Settings and turn context. Resolving it
/// never creates a directory or persists the fallback as a user preference.
pub(super) fn effective_root(db: &Connection) -> Result<PathBuf, AppStorageError> {
    if let Some(path) = configured_root(db)? {
        return Ok(path);
    }
    let home = butler_platform::user_dirs::non_empty_home_dir().ok_or_else(|| {
        AppStorageError::new(
            AppStorageCode::ProjectWorkspaceUnavailable,
            "User home directory is unavailable.",
        )
    })?;
    absolute_root(home.join("butler-workspace"))
}

/// Read the current setting without substituting a workspace when it is unset.
pub(super) fn configured_root(db: &Connection) -> Result<Option<PathBuf>, AppStorageError> {
    let encoded: Option<String> = db
        .query_row(
            "SELECT value_json FROM app_settings WHERE key='default-project-workspace-root'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(AppStorageError::sqlite)?;
    let stored = encoded
        .as_deref()
        .and_then(|value| serde_json::from_str::<Value>(value).ok())
        .and_then(|value| value.as_str().map(str::to_owned))
        .filter(|value| !butler_core::public_text::trim_js_whitespace(value).is_empty());
    let Some(path) = stored.map(PathBuf::from) else {
        return Ok(None);
    };
    absolute_root(path).map(Some)
}

fn absolute_root(path: PathBuf) -> Result<PathBuf, AppStorageError> {
    if path.is_absolute() {
        Ok(path)
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .map_err(|error| {
                AppStorageError::new(
                    AppStorageCode::ProjectWorkspaceUnavailable,
                    error.to_string(),
                )
                .with_source(error)
            })
    }
}

impl AppApplication {
    pub(super) async fn archived_projects_owned(
        &self,
    ) -> Result<Vec<(String, AppProjectSummary)>, GatewayApplicationError> {
        self.storage.read(rows::archives).await.map_err(app_error)
    }

    pub(in crate::gateway) async fn session_import_project(
        &self,
        folder: String,
    ) -> Result<Option<(String, Option<String>)>, GatewayApplicationError> {
        let workspace = tokio::task::spawn_blocking(move || {
            folder::validate_existing(std::path::Path::new(&folder)).ok()
        })
        .await
        .map_err(GatewayApplicationError::internal_from)?;
        let Some(workspace) = workspace else {
            return Ok(None);
        };
        let path = workspace.to_string_lossy().into_owned();
        self.storage
            .read(move |db| {
                let id = rows::active_by_path(db, &path)?.map(|row| row.id);
                Ok(Some((path, id)))
            })
            .await
            .map_err(app_error)
    }

    pub(crate) async fn create_project_owned(
        &self,
        request: AppCreateProjectRequest,
    ) -> Result<AppCreateProjectResult, GatewayApplicationError> {
        self.project_creation
            .create(self.clone_handle(), request)
            .await
    }

    async fn create_project_transaction(
        &self,
        request: AppCreateProjectRequest,
        root: PathBuf,
        secret: Option<String>,
    ) -> Result<AppCreateProjectResult, GatewayApplicationError> {
        let source = request.source;
        let prepared = tokio::task::spawn_blocking({
            let root = root.clone();
            move || prepare_project(request, &root, secret.as_deref())
        })
        .await
        .map_err(GatewayApplicationError::internal_from)??;
        let (workspace, scratch, display_name) = prepared;
        let clock = self.dependencies.identity_clock.clone();
        let subscribers = self.subscribers.clone();
        let saved = self
            .storage
            .execute({
                let workspace = workspace.clone();
                move |db| {
                    rows::create_or_reuse(
                        db,
                        &subscribers,
                        clock.as_ref(),
                        &workspace,
                        display_name.as_deref(),
                        source,
                    )
                }
            })
            .await;
        let (project, created, event_error) = match saved {
            Ok(value) => value,
            Err(error) => {
                if let Some(scratch) = scratch {
                    let _ = tokio::task::spawn_blocking(move || folder::rollback(&root, &scratch))
                        .await;
                }
                return Err(app_error(error));
            }
        };
        if !created {
            if let Some(scratch) = scratch {
                let _ =
                    tokio::task::spawn_blocking(move || folder::rollback(&root, &scratch)).await;
            }
            return Ok(AppCreateProjectResult { project });
        }
        if let Some(error) = event_error {
            return Err(app_error(error));
        }
        Ok(AppCreateProjectResult { project })
    }

    pub(crate) async fn list_projects(
        &self,
        include_sessions: bool,
    ) -> Result<AppProjectList, GatewayApplicationError> {
        let rows = self.storage.read(rows::list).await.map_err(app_error)?;
        let mut sessions_by_project: HashMap<String, Vec<AppSessionSummary>> = HashMap::new();
        if include_sessions {
            for session in self.list_sessions(Some("project".to_owned()), None).await? {
                if let Some(project_id) = session.project_id.clone() {
                    sessions_by_project
                        .entry(project_id)
                        .or_default()
                        .push(session);
                }
            }
        }
        let heads = git::heads(
            rows.iter()
                .map(|row| PathBuf::from(&row.workspace_path))
                .collect(),
        )
        .await;
        let worktrees = self.session_worktree_branches(&sessions_by_project).await?;
        let projects = rows
            .into_iter()
            .zip(heads)
            .map(|(row, head)| {
                let project_sessions = include_sessions.then(|| {
                    let mut sessions = sessions_by_project
                        .remove(rows::id(&row))
                        .unwrap_or_default();
                    for session in &mut sessions {
                        session.branch = match worktrees.get(&session.session_hint) {
                            Some(branch) => branch.clone(),
                            None => head.branch.clone(),
                        };
                    }
                    sessions
                });
                AppProjectSummary {
                    git: Some(head),
                    ..rows::summary(row, project_sessions)
                }
            })
            .collect();
        Ok(AppProjectList { projects })
    }

    async fn session_worktree_branches(
        &self,
        sessions: &HashMap<String, Vec<AppSessionSummary>>,
    ) -> Result<HashMap<String, Option<String>>, GatewayApplicationError> {
        let ids: Vec<String> = sessions
            .values()
            .flatten()
            .map(|s| s.session_hint.clone())
            .collect();
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        self.dependencies
            .session_workspaces
            .session_branches(ids)
            .await
    }
}

fn prepare_project(
    request: AppCreateProjectRequest,
    root: &Path,
    secret: Option<&str>,
) -> Result<(PathBuf, Option<ScratchFolder>, Option<String>), GatewayApplicationError> {
    let name = request.display_name;
    match request.source {
        AppProjectSource::Scratch => {
            let name = folder::validate_name(name.as_deref())?;
            let scratch = folder::create_scratch(root, &name)?;
            Ok((scratch.path.clone(), Some(scratch), Some(name)))
        }
        AppProjectSource::ExistingFolder => {
            let token = request
                .folder_selection_token
                .as_deref()
                .filter(|value| !butler_core::public_text::trim_js_whitespace(value).is_empty())
                .ok_or_else(|| {
                    error(
                        400,
                        "folder_selection_required",
                        "Project folder selection is required.",
                    )
                })?;
            let path = token::selected_path(token, secret)?;
            folder::validate_existing(Path::new(&path)).map(|path| (path, None, name))
        }
        AppProjectSource::AdminPath => {
            let path = request
                .workspace_path
                .as_deref()
                .filter(|p| !p.is_empty())
                .ok_or_else(|| {
                    error(
                        400,
                        "project_folder_invalid",
                        "Project folder is not available.",
                    )
                })?;
            folder::validate_existing(Path::new(path)).map(|path| (path, None, name))
        }
        AppProjectSource::WorkspaceFolder => {
            workspace_folder::selected(root, request.workspace_path.as_deref())
                .map(|path| (path, None, name))
        }
    }
}

fn error(status: u16, code: &str, message: &str) -> GatewayApplicationError {
    GatewayApplicationError::Public {
        status,
        code: code.to_owned(),
        message: message.to_owned(),
        source: None,
    }
}
