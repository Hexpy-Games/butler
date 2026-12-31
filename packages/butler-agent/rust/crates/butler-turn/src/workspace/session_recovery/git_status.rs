//! A project folder's Git status in one `git status --porcelain=v2
//! --branch` call: branch, uncommitted changes, and commits ahead of and
//! behind the upstream branch.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use crate::workspace::project_git::failed;
use crate::workspace::{
    Commands, GitFiles, ProjectGitInput, StructuredCommandInput, WorkspaceCode, WorkspaceError,
    WorkspaceResult, run_project_git,
};

const STATUS_ARGS: [&str; 5] = [
    "status",
    "--porcelain=v2",
    "--branch",
    "--untracked-files=normal",
    "--ignore-submodules=all",
];
/// The caller bounds the time too; this caps a call nobody cancels.
const STATUS_TIMEOUT_MS: f64 = 10_000.0;
/// Branch names are shown to the user; longer ones are cut.
const MAX_BRANCH_CHARS: usize = 80;

/// The Git status of a project folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectGitStatus {
    /// The checked-out branch; `None` for a detached HEAD.
    pub branch: Option<String>,
    /// Any tracked change or untracked file.
    pub dirty: bool,
    /// Commits the branch has that its upstream lacks (`None`: no upstream).
    pub ahead: Option<u32>,
    /// Commits the upstream has that the branch lacks (`None`: no upstream).
    pub behind: Option<u32>,
}

/// The status of the repository `workspace_path` is in; `None` when it is
/// not in one, Git is missing, or the command failed, was refused or was
/// aborted.
pub(super) async fn project_git_status(
    commands: &Commands,
    host_environment: &Arc<HashMap<String, String>>,
    workspace_path: &str,
    abort: CancellationToken,
) -> WorkspaceResult<Option<ProjectGitStatus>> {
    let input = ProjectGitInput {
        executable: "git".into(),
        arguments: STATUS_ARGS
            .iter()
            .map(|argument| (*argument).into())
            .collect(),
        files: GitFiles::Compared,
        cwd: PathBuf::from(workspace_path),
        config_from: None,
        host_environment: (**host_environment).clone(),
        timeout_ms: STATUS_TIMEOUT_MS,
        abort,
    };
    let output = run_project_git(commands, input)
        .await
        .map_err(WorkspaceError::from)?;
    Ok((!failed(&output)).then(|| parse(&output.stdout)))
}

/// Runs a Git command; its output, or `None` when it failed, printed more than
/// the limit, timed out or was aborted.
pub(super) async fn succeeded(
    commands: &Commands,
    input: StructuredCommandInput,
    output_limit: Option<usize>,
) -> WorkspaceResult<Option<String>> {
    let output = commands
        .submit_limited(input, output_limit)
        .map_err(WorkspaceError::from)?
        .await
        .map_err(|source| {
            WorkspaceError::new(
                WorkspaceCode::WorkspaceRecoveryCommandLost,
                "Git result lost",
            )
            .with_source(source)
        })?;
    Ok((!failed(&output)).then_some(output.stdout))
}

/// Reads `git status --porcelain=v2 --branch` output.
fn parse(stdout: &str) -> ProjectGitStatus {
    let mut status = ProjectGitStatus::default();
    for line in stdout.lines() {
        let Some(header) = line.strip_prefix("# ") else {
            status.dirty |= !line.trim().is_empty();
            continue;
        };
        if let Some(head) = header.strip_prefix("branch.head ") {
            status.branch = (head != "(detached)").then(|| public_branch(head));
        } else if let Some(counts) = header.strip_prefix("branch.ab ") {
            let mut counts = counts.split_whitespace();
            status.ahead = counts.next().and_then(|ahead| count(ahead, '+'));
            status.behind = counts.next().and_then(|behind| count(behind, '-'));
        }
    }
    status
}

fn count(value: &str, sign: char) -> Option<u32> {
    value.strip_prefix(sign)?.parse().ok()
}

/// The branch name without control characters, at most 80 characters.
fn public_branch(name: &str) -> String {
    name.trim()
        .chars()
        .filter(|character| !character.is_control())
        .take(MAX_BRANCH_CHARS)
        .collect()
}
