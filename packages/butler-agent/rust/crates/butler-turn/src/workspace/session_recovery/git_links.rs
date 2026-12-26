//! Where the branches and commits linked to epics stand in a project's local
//! repository.
//!
//! The folder may be a repository someone else prepared, so no call here can
//! run anything the repository's config names:
//!
//! - only plumbing (`for-each-ref`, `cat-file --batch-check`, `rev-list`),
//!   which never reads the index or the worktree, so no filter or index hook
//!   applies; never `git log`, `show` or `status`;
//! - no pager, no `core.fsmonitor`, no optional locks, no system config and
//!   no prompt;
//! - no lazy fetch and no transport at all (`GIT_ALLOW_PROTOCOL=":"`), so a
//!   partial clone cannot fetch a missing object;
//! - no branch name or hash is ever an argument: ids go through stdin.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use butler_canon::store::{GitLink as Link, GitLinkKind as Kind, NewGitLink as NewLink};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use super::git_status::succeeded;
mod observe;
mod refs;
use crate::workspace::{CommandStep, Commands, StructuredCommandInput, WorkspaceResult};
use refs::{Refs, commit_id, commit_titles, lines, parse_refs, unique};

const PREFIX_ARGS: [&str; 4] = [
    "--no-pager",
    "-c",
    "core.fsmonitor=false",
    "--no-optional-locks",
];
const ENVIRONMENT: [(&str, &str); 5] = [
    ("GIT_OPTIONAL_LOCKS", "0"),
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_NO_LAZY_FETCH", "1"),
    ("GIT_ALLOW_PROTOCOL", ":"),
];
/// Inherited variables that would point Git at another repository.
const REPOSITORY_VARIABLES: [&str; 14] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG",
    "GIT_OBJECT_DIRECTORY",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
];
/// The most refs, or commits outside the default branch, that one answer may
/// list; a repository with more is not read.
const LINE_LIMIT: usize = 100_000;
/// The most output one Git call may print; names and messages have no length
/// limit of their own.
const OUTPUT_LIMIT: usize = 16 * 1024 * 1024;
const TIMEOUT_MS: f64 = 3_000.0;
const REF_FORMAT: &str = "--format=%(objectname) %(refname) %(symref)";
const CANDIDATE_COMMITS: &str = "--max-count=50";

/// Where a link stands relative to the default branch.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Working,
    Merged,
    Missing,
}

/// New links looked up in the repository.
#[derive(Clone, Debug, Default)]
pub struct Resolved {
    pub branches: Vec<NewLink>,
    pub commits: Vec<NewLink>,
    /// The first name that is not in the repository.
    pub unknown: Option<String>,
}

/// What can be linked.
#[derive(Serialize, Clone, Debug)]
pub struct Candidates {
    pub branches: Vec<String>,
    pub commits: Vec<CandidateCommit>,
}

#[derive(Serialize, Clone, Debug)]
pub struct CandidateCommit {
    #[serde(rename = "ref")]
    pub name: String,
    pub title: String,
}

struct Cached {
    refs: String,
    links: Vec<(Link, State)>,
}

#[derive(Clone)]
pub(super) struct GitLinks {
    commands: Commands,
    host_environment: Arc<HashMap<String, String>>,
    cache: Arc<Mutex<HashMap<String, Cached>>>,
}

impl GitLinks {
    pub(super) fn new(commands: Commands, host_environment: Arc<HashMap<String, String>>) -> Self {
        Self {
            commands,
            host_environment,
            cache: Arc::default(),
        }
    }

    /// Each link with its state and new observation; `None`: Git could not
    /// answer.
    pub(super) async fn states(
        &self,
        workspace: &str,
        links: Vec<Link>,
        abort: CancellationToken,
    ) -> WorkspaceResult<Option<Vec<(Link, State)>>> {
        let Some(output) = self.refs(workspace, None, &abort).await? else {
            return Ok(None);
        };
        if let Some(cached) = self.cache.lock().get(workspace)
            && cached.refs == output
            && cached.links.iter().map(|(link, _)| link).eq(links.iter())
        {
            return Ok(Some(cached.links.clone()));
        }
        let refs = parse_refs(&output);
        let Some(states) = self.observe(workspace, &refs, links, &abort).await? else {
            return Ok(None);
        };
        let cached = Cached {
            refs: output,
            links: states.clone(),
        };
        self.cache.lock().insert(workspace.to_owned(), cached);
        Ok(Some(states))
    }

    pub(super) async fn resolve(
        &self,
        workspace: &str,
        branches: Vec<String>,
        commits: Vec<String>,
        abort: CancellationToken,
    ) -> WorkspaceResult<Option<Resolved>> {
        let hex = |value: &&String| {
            (7..=64).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
        };
        if let Some(value) = commits.iter().find(|value| !hex(value)) {
            return Ok(Some(unknown(value)));
        }
        let Some(output) = self.refs(workspace, None, &abort).await? else {
            return Ok(None);
        };
        let refs = parse_refs(&output);
        let absent =
            |name: &&String| !refs.local.contains_key(*name) && !refs.origin.contains_key(*name);
        if let Some(name) = branches.iter().find(absent) {
            return Ok(Some(unknown(name)));
        }
        let mut ids = Vec::new();
        if !commits.is_empty() {
            let asked: Vec<String> = commits.iter().map(|c| c.to_ascii_lowercase()).collect();
            let peeled: Vec<String> = asked.iter().map(|c| format!("{c}^{{commit}}")).collect();
            let args = ["cat-file", "--batch-check"];
            let Some(answers) = self.run(workspace, &args, lines(&peeled), &abort).await? else {
                return Ok(None);
            };
            let mut answers = answers.lines();
            for (value, asked) in commits.iter().zip(&asked) {
                let id = answers.next().and_then(commit_id);
                let Some(id) = id.filter(|id| id.starts_with(asked.as_str())) else {
                    return Ok(Some(unknown(value)));
                };
                if !ids.iter().any(|known| known == id) {
                    ids.push(id.to_owned());
                }
            }
        }
        self.new_links(workspace, &refs, branches, ids, &abort)
            .await
    }

    /// The first observation of links that exist.
    async fn new_links(
        &self,
        workspace: &str,
        refs: &Refs,
        branches: Vec<String>,
        ids: Vec<String>,
        abort: &CancellationToken,
    ) -> WorkspaceResult<Option<Resolved>> {
        let mut titles = HashMap::new();
        if !ids.is_empty() {
            let args = [
                "rev-list",
                "--no-walk=unsorted",
                "--pretty=oneline",
                "--stdin",
            ];
            let Some(output) = self.run(workspace, &args, lines(&ids), abort).await? else {
                return Ok(None);
            };
            titles = commit_titles(&output).into_iter().collect();
        }
        let link = |kind, name: String, tip: Option<String>| Link {
            epic_id: String::new(),
            kind,
            title: titles.get(&name).cloned(),
            name,
            tip,
            worked: false,
            pushed_tip: None,
        };
        let links = branches
            .into_iter()
            .map(|name| link(Kind::Branch, name, None))
            .chain(
                ids.iter()
                    .map(|id| link(Kind::Commit, id.clone(), Some(id.clone()))),
            )
            .collect();
        let Some(states) = self.observe(workspace, refs, links, abort).await? else {
            return Ok(None);
        };
        let mut resolved = Resolved::default();
        for (link, _) in states {
            let list = match link.kind {
                Kind::Branch => &mut resolved.branches,
                Kind::Commit => &mut resolved.commits,
            };
            list.push(NewLink {
                name: link.name,
                title: link.title,
                tip: link.tip,
                pushed_tip: link.pushed_tip,
                worked: link.worked,
            });
        }
        Ok(Some(resolved))
    }

    pub(super) async fn candidates(
        &self,
        workspace: &str,
        abort: CancellationToken,
    ) -> WorkspaceResult<Option<Candidates>> {
        let sort = Some("--sort=-committerdate");
        let Some(output) = self.refs(workspace, sort, &abort).await? else {
            return Ok(None);
        };
        let refs = parse_refs(&output);
        let ids = unique(refs.names.iter().flat_map(|name| {
            let local = refs.local.get(name).into_iter();
            local.chain(refs.origin.get(name))
        }));
        let mut commits = String::new();
        if !ids.is_empty() {
            let args = ["rev-list", CANDIDATE_COMMITS, "--pretty=oneline", "--stdin"];
            let Some(output) = self.run(workspace, &args, lines(&ids), &abort).await? else {
                return Ok(None);
            };
            commits = output;
        }
        let default = refs.default_name;
        Ok(Some(Candidates {
            branches: refs
                .names
                .into_iter()
                .filter(|name| default.as_ref() != Some(name))
                .collect(),
            commits: commit_titles(&commits)
                .into_iter()
                .map(|(name, title)| CandidateCommit { name, title })
                .collect(),
        }))
    }

    async fn refs(
        &self,
        workspace: &str,
        sort: Option<&str>,
        abort: &CancellationToken,
    ) -> WorkspaceResult<Option<String>> {
        let limit = format!("--count={LINE_LIMIT}");
        let mut args = vec!["for-each-ref", &limit];
        args.extend(sort);
        args.extend([REF_FORMAT, "refs/heads", "refs/remotes/origin"]);
        let output = self.run(workspace, &args, String::new(), abort).await?;
        Ok(output.filter(|output| output.lines().count() < LINE_LIMIT))
    }

    /// One Git call in the workspace; `None`: it failed.
    async fn run(
        &self,
        workspace: &str,
        args: &[&str],
        stdin: String,
        abort: &CancellationToken,
    ) -> WorkspaceResult<Option<String>> {
        let input = StructuredCommandInput {
            steps: vec![CommandStep {
                executable: "git".into(),
                arguments: PREFIX_ARGS
                    .iter()
                    .chain(args)
                    .map(|argument| (*argument).into())
                    .collect(),
            }],
            cwd: Some(PathBuf::from(workspace)),
            environment: REPOSITORY_VARIABLES
                .iter()
                .map(|name| ((*name).to_owned(), None))
                .chain(
                    ENVIRONMENT
                        .iter()
                        .map(|(name, value)| ((*name).to_owned(), Some((*value).to_owned()))),
                )
                .collect(),
            host_environment: (*self.host_environment).clone(),
            inherit_environment: true,
            stdin,
            timeout_ms: Some(TIMEOUT_MS),
            abort: abort.clone(),
            legacy: None,
        };
        succeeded(&self.commands, input, Some(OUTPUT_LIMIT)).await
    }
}

fn unknown(name: &str) -> Resolved {
    Resolved {
        unknown: Some(name.to_owned()),
        ..Resolved::default()
    }
}
