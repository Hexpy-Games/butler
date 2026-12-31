//! Prepare-only worktree operations used by the App session relocation owner.

mod cleanup;

use std::path::Path;

use super::{Owner, SessionWorktrees, git::GitWorktrees, path};
use crate::workspace::WorkspaceCode;
use crate::workspace::{GitFiles, WorkspaceError, WorkspaceResult};
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

const MARKER_SCHEMA: &str = "butler.session-workspace-binding.v1";

/// Whether a canonicalized path must be a directory.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DirectoryCheck {
    Any,
    Required,
}

/// A plan that works in `workspace_path` directly, without a session worktree.
fn unmanaged_plan(
    input: RelocationWorkspaceInput,
    workspace_path: String,
) -> RelocationWorkspacePlan {
    RelocationWorkspacePlan {
        runtime_session_id: input.runtime_session_id,
        operation_id: input.operation_id,
        workspace_path,
        marker: None,
        created: false,
    }
}

/// A session relocation to plan a workspace for.
#[derive(Clone, Debug)]
pub struct RelocationWorkspaceInput {
    pub runtime_session_id: String,
    pub operation_id: String,
    pub project_path: Option<String>,
    pub project_name: Option<String>,
}

/// Where a relocated session will work (persisted by the relocation owner).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelocationWorkspacePlan {
    pub runtime_session_id: String,
    pub operation_id: String,
    pub workspace_path: String,
    pub marker: Option<RelocationWorkspaceMarker>,
    pub created: bool,
}

/// The worktree marker a relocated session records.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelocationWorkspaceMarker {
    pub schema: String,
    pub ownership: String,
    pub repository_anchor_path: String,
    pub branch: String,
    pub bound_at: String,
}

impl SessionWorktrees {
    /// Plans the workspace of a relocation.
    pub async fn plan_relocation(
        &self,
        input: RelocationWorkspaceInput,
    ) -> WorkspaceResult<RelocationWorkspacePlan> {
        self.submit(move |owner| async move { owner.plan_relocation(input).await })
            .await
    }

    /// Creates the planned worktree.
    pub async fn prepare_relocation(
        &self,
        plan: RelocationWorkspacePlan,
    ) -> WorkspaceResult<RelocationWorkspacePlan> {
        self.submit(move |owner| async move { owner.prepare_relocation(plan).await })
            .await
    }

    /// Discards a prepared worktree the plan owns.
    pub async fn discard_relocation(&self, plan: RelocationWorkspacePlan) -> WorkspaceResult<bool> {
        self.submit(move |owner| async move { cleanup::discard(owner.as_ref(), plan).await })
            .await
    }

    async fn submit<T, F, Fut>(&self, operation: F) -> WorkspaceResult<T>
    where
        T: Send + 'static,
        F: FnOnce(std::sync::Arc<Owner>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = WorkspaceResult<T>> + Send + 'static,
    {
        let (tx, rx) = oneshot::channel();
        {
            let state = self.inner.state.lock();
            if state.closing {
                return Err(WorkspaceError::new(
                    WorkspaceCode::SessionWorktreeOwnerClosed,
                    "Session worktree owner is closed",
                ));
            }
            let owner = std::sync::Arc::clone(&self.inner);
            self.inner.jobs.spawn(async move {
                let _ = tx.send(operation(owner).await);
            });
        }
        rx.await.map_err(|source| {
            WorkspaceError::new(
                WorkspaceCode::SessionWorktreeOwnerLost,
                "Session worktree operation stopped",
            )
            .with_source(source)
        })?
    }
}

impl Owner {
    async fn plan_relocation(
        &self,
        input: RelocationWorkspaceInput,
    ) -> WorkspaceResult<RelocationWorkspacePlan> {
        let session_id = input.runtime_session_id.clone();
        let lock = self.session_lock(&session_id);
        let result = {
            let _guard = lock.lock().await;
            self.plan_relocation_unlocked(input).await
        };
        self.release_session_lock(&session_id, &lock);
        result
    }

    /// Plans where a relocated session will work: the Butler data directory
    /// without a project, the project itself outside git, else a deterministic
    /// session worktree owned by the plan.
    async fn plan_relocation_unlocked(
        &self,
        input: RelocationWorkspaceInput,
    ) -> WorkspaceResult<RelocationWorkspacePlan> {
        let Some(project_path) = input.project_path.clone() else {
            let data = self.butler_data.to_string_lossy().into_owned();
            let workspace_path = self.canonical_directory(data, DirectoryCheck::Any).await?;
            return Ok(unmanaged_plan(input, workspace_path));
        };
        let canonical_project = self
            .canonical_directory(project_path, DirectoryCheck::Required)
            .await?;
        let git = self.git();
        let anchor = match git.repository_anchor(&canonical_project).await? {
            Ok(anchor) => anchor,
            Err(WorkspaceCode::GitRepositoryRequired) => {
                return Ok(unmanaged_plan(input, canonical_project));
            }
            Err(code) => return Err(workspace_error(code)),
        };
        let branch = super::short_session_worktree_branch(&format!(
            "{}:{}",
            input.runtime_session_id, input.operation_id
        ));
        let target = self.deterministic_target(&input, &branch).await?;
        if !self
            .worktree_bound_at(&git, &anchor, &branch, &target)
            .await?
            && git.occupied(&target).await?
        {
            return Err(workspace_error(WorkspaceCode::WorktreeTargetOccupied));
        }
        let bound_at = self
            .clock
            .iso_from_epoch_millis(self.clock.now_epoch_millis())?;
        Ok(RelocationWorkspacePlan {
            runtime_session_id: input.runtime_session_id,
            operation_id: input.operation_id,
            workspace_path: target,
            marker: Some(RelocationWorkspaceMarker {
                schema: MARKER_SCHEMA.into(),
                ownership: "session".into(),
                repository_anchor_path: anchor,
                branch,
                bound_at,
            }),
            // The plan records ownership of the deterministic target whether
            // it already exists or is created by the following prepare step.
            created: true,
        })
    }

    async fn canonical_directory(
        &self,
        path: String,
        check: DirectoryCheck,
    ) -> WorkspaceResult<String> {
        let canonical = self
            .files
            .run(move || {
                let canonical = path::canonical_path(&path)?;
                if check == DirectoryCheck::Required && !canonical.is_dir() {
                    return Err(std::io::Error::other("workspace is not a directory"));
                }
                Ok(canonical)
            })
            .await
            .map_err(WorkspaceError::from)?
            .map_err(io_error)?;
        Ok(canonical.to_string_lossy().into_owned())
    }

    async fn deterministic_target(
        &self,
        input: &RelocationWorkspaceInput,
        branch: &str,
    ) -> WorkspaceResult<String> {
        let data = self.butler_data.clone();
        let session = input.runtime_session_id.clone();
        let branch = branch.to_owned();
        let project_name = input.project_name.clone();
        self.files
            .run(move || {
                path::deterministic_target(&data, &session, &branch, project_name.as_deref())
            })
            .await
            .map_err(WorkspaceError::from)?
            .map_err(io_error)
    }

    /// Whether `target` is already a linked worktree of `branch`.
    async fn worktree_bound_at(
        &self,
        git: &GitWorktrees<'_>,
        anchor: &str,
        branch: &str,
        target: &str,
    ) -> WorkspaceResult<bool> {
        let entries = git
            .list(anchor, self.shutdown.child_token())
            .await?
            .map_err(workspace_error)?;
        for entry in entries {
            if entry.branch.as_deref() == Some(branch)
                && git.same_path(&entry.path.to_string_lossy(), target).await?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn prepare_relocation(
        &self,
        plan: RelocationWorkspacePlan,
    ) -> WorkspaceResult<RelocationWorkspacePlan> {
        let lock = self.session_lock(&plan.runtime_session_id);
        let result = {
            let _guard = lock.lock().await;
            self.prepare_relocation_unlocked(plan.clone()).await
        };
        self.release_session_lock(&plan.runtime_session_id, &lock);
        result
    }

    async fn prepare_relocation_unlocked(
        &self,
        plan: RelocationWorkspacePlan,
    ) -> WorkspaceResult<RelocationWorkspacePlan> {
        let Some(marker) = plan.marker.as_ref() else {
            return Ok(plan);
        };
        self.validate_plan_path(&plan).await?;
        let data = self.butler_data.clone();
        let target = plan.workspace_path.clone();
        self.files
            .run(move || path::ensure_target_root(&data, &target))
            .await
            .map_err(WorkspaceError::from)?
            .map_err(io_error)?;
        let git = self.git();
        let abort = self.shutdown.child_token();
        let entries = git
            .list(&marker.repository_anchor_path, abort.clone())
            .await?
            .map_err(workspace_error)?;
        let mut existing = false;
        for entry in entries {
            if entry.branch.as_deref() == Some(marker.branch.as_str())
                && git
                    .same_path(&entry.path.to_string_lossy(), &plan.workspace_path)
                    .await?
            {
                existing = true;
                break;
            }
        }
        if !existing && git.occupied(&plan.workspace_path).await? {
            return Err(workspace_error(WorkspaceCode::WorktreeTargetOccupied));
        }
        if !existing {
            let output = git
                .run(
                    &marker.repository_anchor_path,
                    vec![
                        "worktree".into(),
                        "add".into(),
                        "-b".into(),
                        marker.branch.clone(),
                        plan.workspace_path.clone(),
                        "HEAD".into(),
                    ],
                    GitFiles::CheckedOut,
                    abort.clone(),
                )
                .await?;
            if let Some(code) =
                super::git::command_failure(&output, WorkspaceCode::WorktreePreparationFailed)
            {
                return Err(workspace_error(code));
            }
        }
        match git
            .validate(
                &marker.repository_anchor_path,
                &plan.workspace_path,
                &marker.branch,
                abort,
            )
            .await?
        {
            Ok(_) => Ok(plan),
            Err(code) => Err(workspace_error(code)),
        }
    }

    fn git(&self) -> GitWorktrees<'_> {
        GitWorktrees::new(&self.commands, &self.files, &self.host_environment)
    }

    async fn validate_plan_path(&self, plan: &RelocationWorkspacePlan) -> WorkspaceResult<()> {
        validate_plan(plan)?;
        let data = self.butler_data.clone();
        let target = plan.workspace_path.clone();
        self.files
            .run(move || path::validate_target_root(&data, &target))
            .await
            .map_err(WorkspaceError::from)?
            .map_err(io_error)
    }
}

fn validate_plan(plan: &RelocationWorkspacePlan) -> WorkspaceResult<()> {
    let Some(marker) = plan.marker.as_ref() else {
        return Err(workspace_error(WorkspaceCode::RelocationPlanInvalid));
    };
    if marker.schema != MARKER_SCHEMA
        || marker.ownership != "session"
        || !Path::new(&marker.repository_anchor_path).is_absolute()
        || !path::safe_ref(&marker.branch, path::Head::Rejected)
        || plan.operation_id.is_empty()
    {
        return Err(workspace_error(WorkspaceCode::RelocationPlanInvalid));
    }
    Ok(())
}

fn workspace_error(code: WorkspaceCode) -> WorkspaceError {
    WorkspaceError::new(code, "Session relocation workspace operation failed")
}

fn io_error(error: std::io::Error) -> WorkspaceError {
    WorkspaceError::new(WorkspaceCode::SessionWorktreeIo, error.to_string()).with_source(error)
}
