//! Git that Butler runs in a project folder, outside the command sandbox.
//!
//! Contained commands may write the folder, `.git` included, and Git runs
//! programs that a repository's config and hooks name. Git that Butler starts
//! in a project never runs a program the repository names:
//!
//! - `core.fsmonitor`, the untracked cache and signature display are turned
//!   off, and the hooks folder points nowhere, all on the command line, which
//!   overrides every config file;
//! - there is no pager, and no optional locks, so reading does not rewrite
//!   the index;
//! - Git never prompts, never fetches lazily and may use no transport;
//! - content filters are emptied when files are compared with the index, so
//!   they are compared unfiltered;
//! - files are written into a new checkout only when the repository names no
//!   smudge or process filter; its clean filters are emptied, and the filters
//!   of the user's own config keep working;
//! - a filter key with `=` or non-ASCII text cannot be overridden reliably on
//!   the command line and is refused;
//! - a new checkout is refused when the repository has a conditional include,
//!   which may match only there.

use std::collections::HashMap;
use std::path::PathBuf;

use tokio_util::sync::CancellationToken;

use super::{
    CommandCode, CommandError, CommandStep, Commands, StructuredCommandInput,
    StructuredCommandOutput,
};

const GLOBAL_ARGS: [&str; 10] = [
    "--no-pager",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.untrackedCache=false",
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "log.showSignature=false",
    "--no-optional-locks",
];
const ENVIRONMENT: [(&str, &str); 4] = [
    ("GIT_OPTIONAL_LOCKS", "0"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_NO_LAZY_FETCH", "1"),
    ("GIT_ALLOW_PROTOCOL", ":"),
];
const REFUSAL: &str =
    "The repository's own configuration names a program for its files; Git was not run.";

/// What a Git call does with the project's files; Git runs content filters for them.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GitFiles {
    /// Only refs, commits and settings.
    Untouched,
    /// Compares the files with the index.
    Compared,
    /// Writes files into a new checkout.
    CheckedOut,
}

/// One Git call in a project folder.
pub struct ProjectGitInput {
    pub executable: String,
    pub arguments: Vec<String>,
    pub files: GitFiles,
    pub cwd: PathBuf,
    pub host_environment: HashMap<String, String>,
    pub timeout_ms: f64,
    pub abort: CancellationToken,
}

/// `git status` of one folder, NUL-separated. Submodules have configs of their own, so only their checked-out commit is compared.
pub const PORCELAIN_STATUS: [&str; 5] = [
    "status",
    "--porcelain=v1",
    "-z",
    "--untracked-files=all",
    "--ignore-submodules=dirty",
];

/// Runs Git so that no program the repository names is run.
pub async fn run_project_git(
    commands: &Commands,
    input: ProjectGitInput,
) -> Result<StructuredCommandOutput, CommandError> {
    let listing: &[&str] = match input.files {
        GitFiles::Untouched => &[],
        GitFiles::Compared => &["config", "--list", "--name-only", "-z"],
        GitFiles::CheckedOut => &["config", "--list", "--show-scope", "--name-only", "-z"],
    };
    let mut arguments = Vec::new();
    if !listing.is_empty() {
        let listing = listing.iter().map(|argument| (*argument).into()).collect();
        let keys = submit(commands, &input, listing).await?;
        if failed(&keys) {
            return Ok(keys);
        }
        let Some(overrides) = filter_overrides(&keys.stdout, input.files) else {
            return Ok(refusal());
        };
        arguments = overrides;
    }
    arguments.extend(input.arguments.iter().cloned());
    submit(commands, &input, arguments).await
}

/// Whether a call did not succeed.
pub(super) fn failed(output: &StructuredCommandOutput) -> bool {
    output.cancelled || output.timed_out || output.error.is_some() || output.exit_code != Some(0)
}

async fn submit(
    commands: &Commands,
    input: &ProjectGitInput,
    arguments: Vec<String>,
) -> Result<StructuredCommandOutput, CommandError> {
    let request = StructuredCommandInput {
        steps: vec![CommandStep {
            executable: input.executable.clone(),
            arguments: GLOBAL_ARGS
                .iter()
                .map(|argument| (*argument).into())
                .chain(arguments)
                .collect(),
        }],
        cwd: Some(input.cwd.clone()),
        environment: ENVIRONMENT
            .iter()
            .map(|(name, value)| ((*name).to_owned(), Some((*value).to_owned())))
            .collect(),
        host_environment: input.host_environment.clone(),
        inherit_environment: true,
        stdin: String::new(),
        timeout_ms: Some(input.timeout_ms),
        abort: input.abort.clone(),
        legacy: None,
    };
    commands
        .submit_structured(request)?
        .await
        .map_err(|source| {
            CommandError::new(CommandCode::CommandSettlementLost, "Git result lost")
                .with_source(source)
        })
}

/// The arguments that empty the content filters a NUL-separated key listing
/// names; `None`: Git must not run.
fn filter_overrides(listing: &str, files: GitFiles) -> Option<Vec<String>> {
    let mut records = listing.split('\0').filter(|record| !record.is_empty());
    let mut overrides = Vec::new();
    while let Some(mut key) = records.next() {
        if files == GitFiles::CheckedOut {
            // The record read is the scope; its key follows.
            let scope = key;
            key = records.next()?;
            if !matches!(scope, "local" | "worktree") {
                continue;
            }
            if key.starts_with("includeif.") {
                return None;
            }
        }
        let Some((name, variable)) = key
            .strip_prefix("filter.")
            .and_then(|rest| rest.rsplit_once('.'))
        else {
            continue;
        };
        if !matches!(variable, "clean" | "smudge" | "process") {
            continue;
        }
        if key.contains('=')
            || !key.is_ascii()
            || (files == GitFiles::CheckedOut && variable != "clean")
        {
            return None;
        }
        overrides.extend([
            "-c".into(),
            format!("{key}="),
            "-c".into(),
            format!("filter.{name}.required=false"),
        ]);
    }
    Some(overrides)
}

fn refusal() -> StructuredCommandOutput {
    StructuredCommandOutput {
        stdout: String::new(),
        stderr: REFUSAL.into(),
        exit_code: None,
        timed_out: false,
        cancelled: false,
        duration_ms: 0,
        error: None,
    }
}
