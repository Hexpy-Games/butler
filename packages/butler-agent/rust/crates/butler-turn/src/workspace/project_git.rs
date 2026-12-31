//! Git that Butler runs in a project folder, outside the command sandbox.
//!
//! Contained commands may write the folder, `.git` included, and Git runs
//! programs that a repository's config and hooks name. Git that Butler starts
//! in a project never runs a program the repository names:
//!
//! - `core.fsmonitor`, the untracked cache and signature display are turned
//!   off, the hooks folder points nowhere and every hook defined in config is
//!   disabled, all on the command line, which overrides every config file;
//! - there is no pager, and no optional locks, so reading does not rewrite
//!   the index;
//! - Git never prompts, never fetches lazily and may use no transport;
//! - content filters of every scope are emptied when files are compared with
//!   the index, since a user's filter program may itself run what the
//!   repository's config names; the cost is that a file whose stat data does
//!   not settle it can show as modified in a repository with a converting
//!   filter;
//! - files are written into a new checkout only when the repository names no
//!   smudge or process filter, and its clean filters are emptied; the filters
//!   of the user's own config keep working there, and what such a program
//!   reads from the repository's config is outside this rule;
//! - a filter or hook name with `=` or non-ASCII text cannot be overridden
//!   reliably on the command line and is refused;
//! - a new checkout is refused when the repository has a conditional include,
//!   which may match only there, or an include in a worktree's own config,
//!   which is copied there and may then resolve to another file.
//!
//! The config is read before the call, so a command still running in the
//! background can change it in between; only running Git inside the command
//! sandbox would close that.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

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

/// What a Git call does in the project; it decides which programs Git could run.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GitFiles {
    /// Only reads; Git runs no hook or filter.
    Untouched,
    /// Compares files with the index or changes refs.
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
    /// The folder whose config is listed when it is not `cwd`: a call may act
    /// on another worktree, whose config names that worktree's programs.
    pub config_from: Option<PathBuf>,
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
        let folder = input.config_from.as_deref().unwrap_or(&input.cwd);
        let keys = submit(commands, &input, folder, listing).await?;
        if failed(&keys) {
            return Ok(keys);
        }
        let Some(overrides) = program_overrides(&keys.stdout, input.files) else {
            return Ok(refusal());
        };
        arguments = overrides;
    }
    arguments.extend(input.arguments.iter().cloned());
    submit(commands, &input, &input.cwd, arguments).await
}

/// Whether a call did not succeed.
pub(super) fn failed(output: &StructuredCommandOutput) -> bool {
    output.cancelled || output.timed_out || output.error.is_some() || output.exit_code != Some(0)
}

async fn submit(
    commands: &Commands,
    input: &ProjectGitInput,
    cwd: &Path,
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
        cwd: Some(cwd.to_path_buf()),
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

/// The arguments that disable the hooks and empty the content filters a
/// NUL-separated key listing names; `None`: Git must not run.
fn program_overrides(listing: &str, files: GitFiles) -> Option<Vec<String>> {
    let mut records = listing.split('\0').filter(|record| !record.is_empty());
    let mut overrides = Vec::new();
    let mut hooks = HashSet::new();
    while let Some(mut key) = records.next() {
        let mut scope = None;
        if files == GitFiles::CheckedOut {
            // The record read is the scope; its key follows.
            scope = Some(key);
            key = records.next()?;
        }
        if let Some((name, _)) = named(key, "hook.") {
            if !overridable(name) {
                return None;
            }
            if hooks.insert(name) {
                overrides.extend(["-c".into(), format!("hook.{name}.enabled=false")]);
            }
            continue;
        }
        if scope.is_some_and(|scope| !matches!(scope, "local" | "worktree")) {
            continue;
        }
        if scope.is_some_and(|scope| {
            key.starts_with("includeif.") || (scope == "worktree" && key == "include.path")
        }) {
            return None;
        }
        let Some((name, variable)) = named(key, "filter.") else {
            continue;
        };
        if !matches!(variable, "clean" | "smudge" | "process") {
            continue;
        }
        if !overridable(key) || (files == GitFiles::CheckedOut && variable != "clean") {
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

/// The name and variable of a `<section><name>.<variable>` key.
fn named<'a>(key: &'a str, section: &str) -> Option<(&'a str, &'a str)> {
    key.strip_prefix(section)?.rsplit_once('.')
}

/// Whether `-c` reliably reaches the setting of this name.
fn overridable(name: &str) -> bool {
    !name.contains('=') && name.is_ascii()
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
