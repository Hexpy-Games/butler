//! Source project-session worktree provisioning over the existing binding owner.

mod relocation;

use std::path::Path;
use std::sync::Arc;

use serde_json::{Map, Value};

use butler_canon::store::GitLink as Link;
use butler_gateway::gateway::{
    AppProjectGit, AppSessionWorkspaceProvisioner, AppSessionWorkspaceSnapshot, ApplicationFuture,
    GatewayApplicationError,
};
use butler_turn::btcc::{Btcc, SubsessionService};
use butler_turn::conversation::AgentConversationStore;
use butler_turn::workspace::{
    BindSessionWorktreeInput, BindSessionWorktreeResult, GitCandidates, GitHosting, GitShown,
    GitSnapshot, OwnOptional, ProjectFacts, ProjectWorkspaceInspection, ResolvedGitLinks,
    SessionBindingStore, SessionLifecycleState, SessionRole, SessionWorkspaceAuthority,
    SessionWorkspaceRecovery, SessionWorkspaceValidation, SessionWorktreeAction, SessionWorktrees,
    UpsertSessionBinding, WorkspaceReference, short_session_worktree_branch,
};

pub(crate) struct AppSessionWorkspaces {
    bindings: SessionBindingStore,
    worktrees: SessionWorktrees,
    recovery: SessionWorkspaceRecovery,
    subsessions: Arc<SubsessionService>,
    btcc: Btcc,
    conversations: Arc<AgentConversationStore>,
}

impl AppSessionWorkspaces {
    pub(crate) fn for_runtime(runtime: &crate::host::AgentRuntime) -> Self {
        Self::new(
            runtime.bindings.clone(),
            runtime.session_worktrees.clone(),
            runtime.workspace_recovery.clone(),
            runtime.subsessions.clone(),
            runtime.btcc.clone(),
            runtime.conversations.clone(),
        )
    }

    pub(crate) fn new(
        bindings: SessionBindingStore,
        worktrees: SessionWorktrees,
        recovery: SessionWorkspaceRecovery,
        subsessions: Arc<SubsessionService>,
        btcc: Btcc,
        conversations: Arc<AgentConversationStore>,
    ) -> Self {
        Self {
            bindings,
            worktrees,
            recovery,
            subsessions,
            btcc,
            conversations,
        }
    }
}

impl AppSessionWorkspaceProvisioner for AppSessionWorkspaces {
    fn provision(
        &self,
        snapshot: AppSessionWorkspaceSnapshot,
        server_shutdown: tokio_util::sync::CancellationToken,
    ) -> ApplicationFuture<()> {
        let bindings = self.bindings.clone();
        let worktrees = self.worktrees.clone();
        Box::pin(async move {
            if bindings
                .get_by_session_id(&snapshot.runtime_session_id)
                .await
                .map_err(GatewayApplicationError::internal_from)?
                .is_some()
            {
                return Err(provisioning_error());
            }
            let (provider, _) = snapshot
                .model
                .split_once('/')
                .ok_or_else(provisioning_error)?;
            let mut metadata = Map::<String, Value>::new();
            metadata.insert("source".into(), "app-project-session-creation".into());
            metadata.insert("appSessionKind".into(), "project".into());
            metadata.insert("accessMode".into(), snapshot.access_mode.into());
            metadata.insert("reasoning_effort".into(), snapshot.reasoning_effort.into());
            metadata.insert("plan_mode".into(), snapshot.plan_mode.into());
            bindings
                .upsert(UpsertSessionBinding {
                    session_id: snapshot.runtime_session_id.clone(),
                    role: SessionRole::Butler,
                    project_id: Some(snapshot.project_id.clone()),
                    app_project_id: OwnOptional::Value(snapshot.project_id),
                    ledger_project_id: snapshot
                        .ledger_project_id
                        .map_or(OwnOptional::Absent, OwnOptional::Value),
                    workspace_path: snapshot.workspace_path.clone(),
                    runtime_adapter_id: "btcc-turn-runtime".into(),
                    model_provider_id: if provider.is_empty() {
                        "openai"
                    } else {
                        provider
                    }
                    .into(),
                    model_ref: snapshot.model,
                    runtime_session_ref: None,
                    provider_thread_ref: None,
                    transport_bindings: Vec::new(),
                    lifecycle_state: Some(SessionLifecycleState::Active),
                    created_at: None,
                    updated_at: None,
                    last_active_at: None,
                    metadata: Some(metadata),
                })
                .await
                .map_err(GatewayApplicationError::internal_from)?;
            let result = worktrees
                .bind(BindSessionWorktreeInput {
                    action: SessionWorktreeAction::Create,
                    branch: short_session_worktree_branch(&snapshot.session_id),
                    start_point: Some("HEAD".into()),
                    session_id: snapshot.runtime_session_id.clone(),
                    project_name: Some(snapshot.display_name),
                    workspace_reference: WorkspaceReference::new(Path::new(
                        &snapshot.workspace_path,
                    )),
                    abort: server_shutdown,
                })
                .await;
            // A failed bind clears the binding, then reports its outcome.
            let failed = match result {
                Ok(BindSessionWorktreeResult::Bound { .. }) => None,
                Ok(BindSessionWorktreeResult::Failed {
                    code: "git_not_installed" | "git_repository_required",
                    ..
                }) => Some(Ok(())),
                Ok(BindSessionWorktreeResult::Failed { .. }) => Some(Err(provisioning_error())),
                Err(_) => Some(Err(GatewayApplicationError::internal())),
            };
            match failed {
                None => Ok(()),
                Some(outcome) => {
                    bindings
                        .delete_session(&snapshot.runtime_session_id)
                        .await
                        .map_err(GatewayApplicationError::internal_from)?;
                    outcome
                }
            }
        })
    }

    fn download_workspace(
        &self,
        query: butler_gateway::gateway::AppSessionBranchQuery,
    ) -> ApplicationFuture<Option<String>> {
        let recovery = self.recovery.clone();
        Box::pin(async move {
            let recovered = recovery
                .recover(
                    &query.runtime_session_id,
                    query.project_workspace_path.as_deref(),
                    tokio_util::sync::CancellationToken::new(),
                )
                .await
                .map_err(GatewayApplicationError::internal_from)?;
            match recovered.authority {
                SessionWorkspaceAuthority::Project { workspace_path } => Ok(workspace_path),
                SessionWorkspaceAuthority::SessionFolder { workspace_path, .. } => {
                    Ok(Some(workspace_path))
                }
                SessionWorkspaceAuthority::SessionWorktree { workspace_path, .. }
                    if matches!(
                        recovered.validation,
                        SessionWorkspaceValidation::Valid { .. }
                    ) =>
                {
                    Ok(Some(workspace_path))
                }
                _ => Err(provisioning_error()),
            }
        })
    }
    fn branch_info(
        &self,
        query: butler_gateway::gateway::AppSessionBranchQuery,
        cancellation: tokio_util::sync::CancellationToken,
    ) -> ApplicationFuture<Value> {
        let recovery = self.recovery.clone();
        Box::pin(async move {
            let recovered = recovery
                .recover(
                    &query.runtime_session_id,
                    query.project_workspace_path.as_deref(),
                    cancellation.clone(),
                )
                .await
                .map_err(GatewayApplicationError::internal_from)?;
            let value = match recovered.authority {
                SessionWorkspaceAuthority::Unavailable {
                    workspace_label,
                    error_code,
                    ..
                } => serde_json::json!({
                    "available":false,"workspace_mode":"unknown",
                    "safe_status":"Session worktree unavailable",
                    "safe_error_code":error_code,"workspace_binding":"session_worktree",
                    "workspace_label":workspace_label,"workspace_status":"unavailable"
                }),
                SessionWorkspaceAuthority::SessionWorktree {
                    branch,
                    workspace_label,
                    ..
                } => match recovered.validation {
                    SessionWorkspaceValidation::Valid { dirty, .. } => serde_json::json!({
                        "available":true,"workspace_mode":"git","branch_name":branch,
                        "safe_status":format!("Git branch {branch}"),"workspace_binding":"session_worktree",
                        "workspace_label":workspace_label,"workspace_status":"available","dirty":dirty
                    }),
                    SessionWorkspaceValidation::Invalid { code } => serde_json::json!({
                        "available":false,"workspace_mode":"unknown",
                        "safe_status":if code == "git_not_installed" {"Git is not installed"} else {"Session worktree unavailable"},
                        "safe_error_code":if code == "git_not_installed" {code} else {"session_workspace_unavailable"},
                        "workspace_binding":"session_worktree","workspace_label":workspace_label,
                        "workspace_status":"unavailable"
                    }),
                },
                SessionWorkspaceAuthority::SessionFolder { workspace_path, .. }
                    if !butler_turn::workspace::is_chat_folder(Path::new(&workspace_path)) =>
                {
                    let mut value =
                        folder_info(&recovery, &workspace_path, "session_folder", cancellation)
                            .await?;
                    value["workspace_path"] = workspace_path.into();
                    value
                }
                SessionWorkspaceAuthority::Project { .. }
                | SessionWorkspaceAuthority::SessionFolder { .. } => {
                    let Some(path) = query.project_workspace_path.as_deref() else {
                        return Ok(serde_json::json!({
                            "available":false,"workspace_mode":"none","safe_status":"No project workspace"
                        }));
                    };
                    folder_info(&recovery, path, "project", cancellation).await?
                }
            };
            Ok(value)
        })
    }

    fn session_branches(
        &self,
        runtime_session_ids: Vec<String>,
    ) -> ApplicationFuture<std::collections::HashMap<String, Option<String>>> {
        let recovery = self.recovery.clone();
        Box::pin(async move {
            recovery
                .session_branches(runtime_session_ids)
                .await
                .map_err(GatewayApplicationError::internal_from)
        })
    }

    fn project_git(
        &self,
        workspace_path: String,
        cancellation: tokio_util::sync::CancellationToken,
    ) -> ApplicationFuture<Option<AppProjectGit>> {
        let recovery = self.recovery.clone();
        Box::pin(async move {
            let status = recovery
                .project_git_status(&workspace_path, cancellation)
                .await
                .map_err(GatewayApplicationError::internal_from)?;
            Ok(status.map(|status| AppProjectGit {
                is_repo: true,
                branch: status.branch,
                dirty: Some(status.dirty),
                ahead: status.ahead,
                behind: status.behind,
            }))
        })
    }

    fn git_snapshot(
        &self,
        workspace_path: String,
        with_remote: bool,
        cancellation: tokio_util::sync::CancellationToken,
    ) -> ApplicationFuture<Option<GitSnapshot>> {
        let recovery = self.recovery.clone();
        Box::pin(async move {
            recovery
                .git_snapshot(&workspace_path, with_remote, cancellation)
                .await
                .map_err(GatewayApplicationError::internal_from)
        })
    }

    fn git_link_states(
        &self,
        workspace_path: String,
        snapshot: GitSnapshot,
        links: Vec<Link>,
        facts: Option<ProjectFacts>,
        cancellation: tokio_util::sync::CancellationToken,
    ) -> ApplicationFuture<Option<Vec<(Link, GitShown)>>> {
        let recovery = self.recovery.clone();
        Box::pin(async move {
            recovery
                .git_link_states(
                    &workspace_path,
                    &snapshot,
                    links,
                    facts.as_ref(),
                    cancellation,
                )
                .await
                .map_err(GatewayApplicationError::internal_from)
        })
    }

    fn git_hosting(&self) -> Option<GitHosting> {
        Some(self.recovery.git_hosting())
    }

    fn git_link_resolve(
        &self,
        workspace_path: String,
        branches: Vec<String>,
        commits: Vec<String>,
        cancellation: tokio_util::sync::CancellationToken,
    ) -> ApplicationFuture<Option<ResolvedGitLinks>> {
        let recovery = self.recovery.clone();
        Box::pin(async move {
            recovery
                .git_link_resolve(&workspace_path, branches, commits, cancellation)
                .await
                .map_err(GatewayApplicationError::internal_from)
        })
    }

    fn git_link_candidates(
        &self,
        workspace_path: String,
        cancellation: tokio_util::sync::CancellationToken,
    ) -> ApplicationFuture<Option<GitCandidates>> {
        let recovery = self.recovery.clone();
        Box::pin(async move {
            recovery
                .git_link_candidates(&workspace_path, cancellation)
                .await
                .map_err(GatewayApplicationError::internal_from)
        })
    }
}

/// A project or moved working folder: its name and Git state.
async fn folder_info(
    recovery: &SessionWorkspaceRecovery,
    path: &str,
    binding: &str,
    cancellation: tokio_util::sync::CancellationToken,
) -> Result<Value, GatewayApplicationError> {
    let label = safe_basename(path);
    Ok(
        match recovery
            .inspect_project(path, cancellation)
            .await
            .map_err(GatewayApplicationError::internal_from)?
        {
            ProjectWorkspaceInspection::Folder => serde_json::json!({
                "available":false,"workspace_mode":"folder","safe_status":"Project workspace",
                "workspace_binding":binding,"workspace_label":label,"workspace_status":"available"
            }),
            ProjectWorkspaceInspection::Git { branch, dirty } => serde_json::json!({
                "available":true,"workspace_mode":"git","branch_name":branch,
                "safe_status":branch.as_ref().map(|name|format!("Git branch {name}")).unwrap_or_else(||"Detached HEAD".into()),
                "workspace_binding":binding,"workspace_label":label,
                "workspace_status":"available","dirty":dirty
            }),
            ProjectWorkspaceInspection::Unavailable { code } => serde_json::json!({
                "available":false,"workspace_mode":"unknown",
                "safe_status":if code == "git_not_installed" {"Git is not installed"} else {"Git workspace unavailable"},
                "safe_error_code":code,"workspace_binding":binding,
                "workspace_label":label,"workspace_status":"unavailable"
            }),
        },
    )
}

fn safe_basename(path: &str) -> String {
    let name = Path::new(path)
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("Project");
    let name: String = name
        .chars()
        .filter(|character| {
            let code = *character as u32;
            code > 31 && code != 127
        })
        .take(80)
        .collect();
    if name.trim().is_empty() {
        "Project".into()
    } else {
        name
    }
}

fn provisioning_error() -> GatewayApplicationError {
    GatewayApplicationError::Public {
        status: 409,
        code: "session_worktree_creation_failed".into(),
        message: "Project session worktree could not be created.".into(),
        source: None,
    }
}
