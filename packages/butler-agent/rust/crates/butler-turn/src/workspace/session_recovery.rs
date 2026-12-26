//! Read-only recovery of the one session workspace reference.

mod authority;
mod git;
mod git_links;
mod git_status;
pub(in crate::workspace) mod path;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use butler_canon::store::GitLink as Link;
use tokio_util::sync::CancellationToken;

use super::git_hosting::{GitHosting, ProjectFacts};
use super::{Commands, SessionBindingStore, WorkspaceFiles, WorkspaceReference, WorkspaceResult};
pub use authority::SessionWorkspaceAuthority;
use authority::{resolve_authority, resolve_without_folder};
pub use git::ProjectWorkspaceInspection;
use git::{inspect_project_workspace, validate_linked_worktree};
use git_links::GitLinks;
pub use git_links::{CandidateCommit, Candidates, Resolved, Shown, Snapshot, State};
pub use git_status::ProjectGitStatus;

/// Whether a session worktree is still valid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionWorkspaceValidation {
    Valid { path: String, dirty: bool },
    Invalid { code: &'static str },
}

pub struct RecoveredSessionWorkspaceReference {
    pub authority: SessionWorkspaceAuthority,
    pub workspace_reference: WorkspaceReference,
    pub validation: SessionWorkspaceValidation,
}

/// Recovers a session's workspace from its binding and marker.
#[derive(Clone)]
pub struct SessionWorkspaceRecovery {
    bindings: SessionBindingStore,
    commands: Commands,
    files: WorkspaceFiles,
    host_environment: Arc<HashMap<String, String>>,
    git_links: GitLinks,
    git_hosting: GitHosting,
}

impl SessionWorkspaceRecovery {
    /// A recovery over the bindings, commands, files and environment.
    pub fn new(
        bindings: SessionBindingStore,
        commands: Commands,
        files: WorkspaceFiles,
        host_environment: Arc<HashMap<String, String>>,
        butler_data: PathBuf,
    ) -> Self {
        Self {
            git_links: GitLinks::new(commands.clone(), host_environment.clone()),
            git_hosting: GitHosting::new(commands.clone(), host_environment.clone(), butler_data),
            bindings,
            commands,
            files,
            host_environment,
        }
    }

    /// See `AppSessionWorkspaceProvisioner::session_branches`: the stored
    /// authority only (no Git, no file reads).
    pub async fn session_branches(
        &self,
        session_ids: Vec<String>,
    ) -> WorkspaceResult<HashMap<String, Option<String>>> {
        let bindings = self.bindings.get_many(session_ids).await?;
        Ok(bindings
            .iter()
            .filter_map(|binding| {
                let branch = match resolve_authority(Some(binding), None) {
                    SessionWorkspaceAuthority::Project { .. } => return None,
                    SessionWorkspaceAuthority::SessionWorktree { branch, .. } => Some(branch),
                    SessionWorkspaceAuthority::SessionFolder { .. }
                    | SessionWorkspaceAuthority::Unavailable { .. } => None,
                };
                Some((binding.session_id.clone(), branch))
            })
            .collect())
    }

    /// The session's recovered workspace.
    pub async fn recover(
        &self,
        session_id: &str,
        project_workspace_path: Option<&str>,
        abort: CancellationToken,
    ) -> WorkspaceResult<RecoveredSessionWorkspaceReference> {
        let binding = self.bindings.get_by_session_id(session_id).await?;
        let authority = self.authority(binding, project_workspace_path).await?;
        if let SessionWorkspaceAuthority::Unavailable { error_code, .. } = &authority {
            let error_code = *error_code;
            return Ok(RecoveredSessionWorkspaceReference {
                authority,
                workspace_reference: WorkspaceReference::unavailable(error_code),
                validation: SessionWorkspaceValidation::Invalid {
                    code: "session_workspace_unavailable",
                },
            });
        }
        let validation = match &authority {
            SessionWorkspaceAuthority::SessionFolder { workspace_path, .. } => {
                SessionWorkspaceValidation::Valid {
                    path: workspace_path.clone(),
                    dirty: false,
                }
            }
            SessionWorkspaceAuthority::Project { workspace_path } => {
                if let Some(path) = workspace_path
                    .as_deref()
                    .filter(|path| !butler_core::public_text::trim_js_whitespace(path).is_empty())
                {
                    SessionWorkspaceValidation::Valid {
                        path: path.to_owned(),
                        dirty: false,
                    }
                } else {
                    SessionWorkspaceValidation::Invalid {
                        code: "session_workspace_unavailable",
                    }
                }
            }
            SessionWorkspaceAuthority::SessionWorktree { workspace_path, .. }
                if workspace_path.is_empty() =>
            {
                SessionWorkspaceValidation::Invalid {
                    code: "session_workspace_unavailable",
                }
            }
            SessionWorkspaceAuthority::SessionWorktree {
                workspace_path,
                marker,
                ..
            } => {
                validate_linked_worktree(
                    &self.commands,
                    &self.files,
                    &self.host_environment,
                    &marker.repository_anchor_path,
                    workspace_path,
                    &marker.branch,
                    abort,
                )
                .await?
            }
            // Returned above; kept total so the match needs no panic.
            SessionWorkspaceAuthority::Unavailable { .. } => SessionWorkspaceValidation::Invalid {
                code: "session_workspace_unavailable",
            },
        };
        let workspace_reference = reference(&validation, &authority);
        Ok(RecoveredSessionWorkspaceReference {
            authority,
            workspace_reference,
            validation,
        })
    }

    /// The binding's authority; a moved folder that is gone (e.g. a removed
    /// worktree) falls back to the folder the session had before its first move.
    async fn authority(
        &self,
        mut binding: Option<super::StoredSessionBinding>,
        project_workspace_path: Option<&str>,
    ) -> WorkspaceResult<SessionWorkspaceAuthority> {
        let authority = resolve_authority(binding.as_ref(), project_workspace_path);
        let SessionWorkspaceAuthority::SessionFolder {
            workspace_path,
            origin_path,
            ..
        } = &authority
        else {
            return Ok(authority);
        };
        let path = std::path::PathBuf::from(workspace_path);
        let present = self
            .files
            .run(move || path.metadata().is_ok_and(|metadata| metadata.is_dir()))
            .await?;
        if present {
            return Ok(authority);
        }
        let origin = origin_path.clone();
        if let Some(binding) = binding.as_mut() {
            binding.workspace_path.clone_from(&origin);
        }
        Ok(resolve_without_folder(binding.as_ref(), Some(&origin)))
    }

    /// Whether a project workspace is a folder or git checkout.
    pub async fn inspect_project(
        &self,
        workspace_path: &str,
        abort: CancellationToken,
    ) -> WorkspaceResult<ProjectWorkspaceInspection> {
        inspect_project_workspace(
            &self.commands,
            &self.files,
            &self.host_environment,
            workspace_path,
            abort,
        )
        .await
    }

    /// What the folder holds, read once per request (`None`: Git could not
    /// answer). `abort` bounds its time.
    pub async fn git_snapshot(
        &self,
        workspace_path: &str,
        with_remote: bool,
        abort: CancellationToken,
    ) -> WorkspaceResult<Option<Snapshot>> {
        self.git_links
            .snapshot(workspace_path, with_remote, abort)
            .await
    }

    /// The state of each linked branch and commit (`None`: Git could not
    /// answer). `abort` bounds its time.
    pub async fn git_link_states(
        &self,
        workspace_path: &str,
        snapshot: &Snapshot,
        links: Vec<Link>,
        facts: Option<&ProjectFacts>,
        abort: CancellationToken,
    ) -> WorkspaceResult<Option<Vec<(Link, Shown)>>> {
        self.git_links
            .states(workspace_path, snapshot, links, facts, abort)
            .await
    }

    /// What the repository's host answered about the linked names.
    pub fn git_hosting(&self) -> GitHosting {
        self.git_hosting.clone()
    }

    /// New links looked up in the repository (`None`: Git could not answer).
    pub async fn git_link_resolve(
        &self,
        workspace_path: &str,
        branches: Vec<String>,
        commits: Vec<String>,
        abort: CancellationToken,
    ) -> WorkspaceResult<Option<Resolved>> {
        self.git_links
            .resolve(workspace_path, branches, commits, abort)
            .await
    }

    /// Branches and recent commits to link (`None`: Git could not answer).
    pub async fn git_link_candidates(
        &self,
        workspace_path: &str,
        abort: CancellationToken,
    ) -> WorkspaceResult<Option<Candidates>> {
        self.git_links.candidates(workspace_path, abort).await
    }

    /// The Git status of the repository a project folder is in (`None`:
    /// not a repository, or Git is unavailable). `abort` bounds its time.
    pub async fn project_git_status(
        &self,
        workspace_path: &str,
        abort: CancellationToken,
    ) -> WorkspaceResult<Option<ProjectGitStatus>> {
        git_status::project_git_status(
            &self.commands,
            &self.files,
            &self.host_environment,
            workspace_path,
            abort,
        )
        .await
    }
}

/// The reference of a recovered workspace; a moved folder's carries its consent.
fn reference(
    validation: &SessionWorkspaceValidation,
    authority: &SessionWorkspaceAuthority,
) -> WorkspaceReference {
    match validation {
        SessionWorkspaceValidation::Valid { path, .. } => {
            let reference = WorkspaceReference::new(std::path::Path::new(path));
            if let SessionWorkspaceAuthority::SessionFolder { consented, .. } = authority {
                reference.set_consent(*consented);
            }
            reference
        }
        SessionWorkspaceValidation::Invalid { code } => WorkspaceReference::unavailable(code),
    }
}
