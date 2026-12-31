use std::collections::HashMap;

use butler_canon::store::GitLink as Link;
use butler_turn::workspace::{
    GitCandidates, GitHosting, GitShown, GitSnapshot, ProjectFacts, ResolvedGitLinks,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::gateway::{ApplicationFuture, GatewayApplicationError};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum AppChatKind {
    #[default]
    Chat,
    Project,
}

impl AppChatKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Project => "project",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct AppCreateSessionInput {
    pub kind: AppChatKind,
    pub title: Option<String>,
    pub project_id: Option<String>,
    pub session_hint: Option<String>,
    /// The sidebar group the new session is placed in (first child); the
    /// group's project scope must match `project_id`.
    pub group_id: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppWorkspaceMode {
    Local,
    Worktree,
}

#[derive(Clone, Debug)]
pub struct AppCreateSessionRequest {
    pub input: AppCreateSessionInput,
    pub workspace_mode: AppWorkspaceMode,
    /// The registered computer the conversation runs on; fixed for its lifetime.
    pub computer_id: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AppCreateSessionResult {
    pub session: AppSessionSummary,
}

pub struct AppSessionWorkspaceSnapshot {
    pub session_id: String,
    pub runtime_session_id: String,
    pub project_id: String,
    pub display_name: String,
    pub workspace_path: String,
    pub ledger_project_id: Option<String>,
    pub model: String,
    pub reasoning_effort: String,
    pub access_mode: String,
    pub plan_mode: bool,
}

pub struct AppSessionBranchQuery {
    pub runtime_session_id: String,
    pub project_workspace_path: Option<String>,
}

pub trait AppSessionWorkspaceProvisioner: Send + Sync + 'static {
    fn provision(
        &self,
        snapshot: AppSessionWorkspaceSnapshot,
        server_shutdown: CancellationToken,
    ) -> ApplicationFuture<()>;
    fn download_workspace(
        &self,
        _query: AppSessionBranchQuery,
    ) -> ApplicationFuture<Option<String>> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
    fn branch_info(
        &self,
        _query: AppSessionBranchQuery,
        _cancellation: CancellationToken,
    ) -> ApplicationFuture<Value> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
    /// Sessions that do not work in their project folder, by runtime session
    /// id, from stored bindings only: the session worktree's branch, or
    /// `None` (moved folder, unusable worktree). Sessions absent from the map
    /// work in their project folder.
    fn session_branches(
        &self,
        _runtime_session_ids: Vec<String>,
    ) -> ApplicationFuture<HashMap<String, Option<String>>> {
        Box::pin(async { Ok(HashMap::new()) })
    }
    /// The Git status of the repository `workspace_path` is in (branch,
    /// dirty, ahead/behind); `None` when it is not in one or Git is
    /// unavailable. The caller bounds the time with `cancellation`.
    fn project_git(
        &self,
        _workspace_path: String,
        _cancellation: CancellationToken,
    ) -> ApplicationFuture<Option<crate::gateway::AppProjectGit>> {
        Box::pin(async { Ok(None) })
    }
    /// One reading of the repository's refs and, when asked, of where
    /// `origin` points (`None`: Git could not answer).
    fn git_snapshot(
        &self,
        _workspace_path: String,
        _with_remote: bool,
        _cancellation: CancellationToken,
    ) -> ApplicationFuture<Option<GitSnapshot>> {
        Box::pin(async { Ok(None) })
    }
    /// The state of each linked branch and commit in the repository, with
    /// what its host answered (`None`: Git could not answer).
    fn git_link_states(
        &self,
        _workspace_path: String,
        _snapshot: GitSnapshot,
        _links: Vec<Link>,
        _facts: Option<ProjectFacts>,
        _cancellation: CancellationToken,
    ) -> ApplicationFuture<Option<Vec<(Link, GitShown)>>> {
        Box::pin(async { Ok(None) })
    }
    /// The owner of what repository hosts answered.
    fn git_hosting(&self) -> Option<GitHosting> {
        None
    }
    /// New links looked up in the repository.
    fn git_link_resolve(
        &self,
        _workspace_path: String,
        _branches: Vec<String>,
        _commits: Vec<String>,
        _cancellation: CancellationToken,
    ) -> ApplicationFuture<Option<ResolvedGitLinks>> {
        Box::pin(async { Ok(None) })
    }
    /// Branches and recent commits to link.
    fn git_link_candidates(
        &self,
        _workspace_path: String,
        _cancellation: CancellationToken,
    ) -> ApplicationFuture<Option<GitCandidates>> {
        Box::pin(async { Ok(None) })
    }
}

pub trait AppSessionWorkProgress: Send + Sync + 'static {
    fn read(&self, runtime_session_id: String) -> ApplicationFuture<Option<AppWorkProgress>>;
}

pub struct AppWorkStreamQuery {
    pub app_session_id: String,
    pub runtime_session_id: String,
    pub current_turn_id: Option<String>,
}

#[derive(Clone, Debug)]
pub struct AppWorkStreamTurnOutcome {
    pub session_id: String,
    pub turn_id: String,
    pub outcome: String,
    pub status_note: String,
}

pub trait AppWorkStreamReader: Send + Sync + 'static {
    fn list_active(&self, query: AppWorkStreamQuery) -> ApplicationFuture<Value>;
    fn reconcile_turn(&self, outcome: AppWorkStreamTurnOutcome) -> ApplicationFuture<()>;
}

#[derive(Clone, Debug, Serialize)]
pub struct AppChatSummary {
    pub epic_ids: Vec<String>,
    pub id: String,
    pub title: String,
    pub kind: AppChatKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct AppImportedConversation {
    pub program: String,
    pub turns: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub through_message_id: Option<String>,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent navigation facts, not mutually exclusive states"
)]
#[derive(Clone, Debug, Serialize)]
pub struct AppSessionSummary {
    pub epic_ids: Vec<String>,
    #[serde(skip)]
    pub latest_turn_id: Option<String>,
    pub skills_used: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work_progress: Option<AppWorkProgress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch_seed: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imported: Option<AppImportedConversation>,
    pub id: String,
    pub kind: AppChatKind,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<AppSessionProject>,
    pub session_hint: String,
    pub created_at: String,
    pub updated_at: String,
    pub last_activity_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_message_preview: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_turn_state: Option<String>,
    pub running_delegated_work: bool,
    pub attention_required: bool,
    /// Where the attention comes from: `self`, `subtask` (only open subtasks
    /// wait, each shown on its own row) or `both`. Absent without attention.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attention_source: Option<&'static str>,
    /// Unfinished delegated subtasks, in start order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub subtasks: Vec<butler_turn::btcc::OpenSubtask>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub safe_status_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub safe_status_label_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub safe_status_label_parameters: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub safe_status_content: Option<Value>,
    /// A finished reply arrived after the owner last read this chat.
    pub unread: bool,
    pub pinned: bool,
    pub archived: bool,
    pub automation_target_count: u64,
    /// The checked-out branch: the session worktree's, else its project
    /// folder's. Filled by project lists (navigation); absent elsewhere.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// The registered computer the chat runs on; absent on this computer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub computer_id: Option<String>,
    /// That computer's name; filled by the session-environment work.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub computer_name: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct AppWorkProgress {
    pub completed: usize,
    pub total: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct AppSessionProject {
    pub id: String,
    pub display_name: String,
}
