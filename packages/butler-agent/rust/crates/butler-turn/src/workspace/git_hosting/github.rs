//! GitHub, asked through the user's `gh` sign-in. Only `gh api graphql` runs,
//! names go in variables, and nothing `gh` prints is logged or passed on.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use butler_platform::launcher;
use parking_lot::Mutex;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{
    Answer, Compared, Failure, Host, HostFuture, OpenPull, Reply, Repository, Target, pull_number,
};
use crate::workspace::{
    CommandCode, CommandStep, Commands, StructuredCommandInput, cached_search_path,
    withheld_from_other_programs,
};

mod answer;
mod query;

const HOST: &str = "github.com";
const ARGUMENTS: [&str; 7] = [
    "api",
    "graphql",
    "--hostname",
    HOST,
    "--include",
    "--input",
    "-",
];
/// Variables that would point `gh` elsewhere or make it print more.
const DROPPED: [&str; 6] = [
    "GH_HOST",
    "GH_REPO",
    "GH_DEBUG",
    "DEBUG",
    "GH_FORCE_TTY",
    "CLICOLOR_FORCE",
];
const SET: [(&str, &str); 3] = [
    ("GH_PROMPT_DISABLED", "1"),
    ("GH_NO_UPDATE_NOTIFIER", "1"),
    ("GH_TELEMETRY", "false"),
];
const TIMEOUT_MS: f64 = 8_000.0;
const OUTPUT_LIMIT: usize = 4 * 1024 * 1024;

pub(super) struct GitHub {
    commands: Commands,
    host_environment: Arc<HashMap<String, String>>,
    butler_data: PathBuf,
    /// The last wait chosen for a limit that named none.
    backoff: Mutex<Option<Duration>>,
}

impl GitHub {
    pub(super) fn new(
        commands: Commands,
        host_environment: Arc<HashMap<String, String>>,
        butler_data: PathBuf,
    ) -> Self {
        Self {
            commands,
            host_environment,
            butler_data,
            backoff: Mutex::default(),
        }
    }

    /// `gh` and the search path it was found in. Only absolute entries are
    /// searched and passed on: a relative one would name a program by the
    /// folder a process happens to run in.
    async fn program() -> Result<(PathBuf, OsString), Failure> {
        let find = |path: Option<OsString>| {
            let entries = std::env::split_paths(&path?)
                .filter(|entry| entry.is_absolute())
                .collect::<Vec<_>>();
            // Joined, no entries would read as one empty entry: this folder.
            if entries.is_empty() {
                return None;
            }
            let path = std::env::join_paths(entries).ok()?;
            let found = launcher::find_executable_in("gh", Some(&path))?;
            Some((found, path))
        };
        if let Some(found) = find(std::env::var_os("PATH")) {
            return Ok(found);
        }
        find(cached_search_path().await).ok_or(Failure::NotInstalled)
    }

    fn environment(&self) -> HashMap<String, String> {
        let mut environment = (*self.host_environment).clone();
        environment.retain(|name, _| {
            !withheld_from_other_programs(OsStr::new(name))
                && !DROPPED
                    .iter()
                    .chain(&["PATH"])
                    .any(|dropped| name.eq_ignore_ascii_case(dropped))
        });
        environment
    }

    /// One `gh api graphql` run.
    async fn send(
        &self,
        query: (String, Value),
        abort: CancellationToken,
    ) -> Result<answer::Response, Failure> {
        let (program, path) = Self::program().await?;
        let (query, variables) = query;
        let mut additions: HashMap<String, Option<String>> = SET
            .iter()
            .map(|(name, value)| ((*name).to_owned(), Some((*value).to_owned())))
            .collect();
        additions.insert("PATH".into(), Some(path.to_string_lossy().into_owned()));
        let input = StructuredCommandInput {
            steps: vec![CommandStep {
                executable: program.to_string_lossy().into_owned(),
                arguments: ARGUMENTS.map(str::to_owned).to_vec(),
            }],
            cwd: Some(self.butler_data.clone()),
            environment: additions,
            host_environment: self.environment(),
            inherit_environment: true,
            stdin: json!({"query":query,"variables":variables}).to_string(),
            timeout_ms: Some(TIMEOUT_MS),
            abort,
            legacy: None,
        };
        let output = self
            .commands
            .submit_limited(input, Some(OUTPUT_LIMIT))
            .map_err(|_| Failure::Unavailable)?
            .await
            .map_err(|_| Failure::Unavailable)?;
        // Signed out, `gh` may leave before it has read its input.
        if output.exit_code == Some(4) {
            return Err(Failure::SignedOut);
        }
        if let Some(error) = &output.error {
            return Err(
                if error.code() == CommandCode::CommandSpawnFailed.as_str() {
                    Failure::NotInstalled
                } else {
                    Failure::Unavailable
                },
            );
        }
        if output.timed_out || output.cancelled {
            return Err(Failure::Unavailable);
        }
        answer::response(&output.stdout, &mut self.backoff.lock())
    }
}

/// `owner/name` as GitHub allows them.
fn repository(owner: &str, name: &str) -> Option<Repository> {
    let sound = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    };
    (sound(owner) && sound(name)).then(|| Repository {
        host: HOST.into(),
        owner: owner.into(),
        name: name.into(),
    })
}

fn web_host(host: Option<&str>) -> bool {
    matches!(host, Some(HOST | "www.github.com"))
}

impl Host for GitHub {
    fn name(&self) -> &'static str {
        HOST
    }

    fn parse_remote(&self, remote: &str) -> Option<Repository> {
        let remote = remote.trim();
        let path = match url::Url::parse(remote) {
            Ok(url) if url.has_host() => {
                let host = url.host_str().map(str::to_ascii_lowercase);
                let ssh = url.scheme() == "ssh" && host.as_deref() == Some("ssh.github.com");
                let known = matches!(url.scheme(), "https" | "http" | "ssh" | "git");
                (known && (ssh || web_host(host.as_deref()))).then(|| url.path().to_owned())?
            }
            _ => {
                let (authority, path) = remote.split_once(':')?;
                let host = authority.rsplit('@').next()?;
                host.eq_ignore_ascii_case(HOST).then(|| path.to_owned())?
            }
        };
        let path = path.trim_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        let (owner, name) = path.split_once('/')?;
        repository(owner, name)
    }

    fn parse_pull(&self, text: &str) -> Option<(Repository, u64)> {
        if let Some(stored) = text.strip_prefix("github.com/") {
            let (path, number) = stored.split_once('#')?;
            let (owner, name) = path.split_once('/')?;
            return Some((repository(owner, name)?, pull_number(number)?));
        }
        let url = url::Url::parse(text).ok()?;
        if !matches!(url.scheme(), "https" | "http") || !web_host(url.host_str()) {
            return None;
        }
        let mut segments = url.path_segments()?;
        let (owner, name) = (segments.next()?, segments.next()?);
        if segments.next()? != "pull" {
            return None;
        }
        Some((repository(owner, name)?, pull_number(segments.next()?)?))
    }

    fn read<'a>(
        &'a self,
        asks: &'a [(Repository, Target)],
        abort: CancellationToken,
    ) -> HostFuture<'a, Vec<Option<Answer>>> {
        Box::pin(async move {
            let response = self.send(query::read(asks), abort).await?;
            Ok(Reply {
                answers: answer::read(asks, &response),
                pause_until: response.pause_until,
            })
        })
    }

    fn compare<'a>(
        &'a self,
        asks: &'a [(Repository, String)],
        abort: CancellationToken,
    ) -> HostFuture<'a, Vec<Compared>> {
        Box::pin(async move {
            let response = self.send(query::compare(asks), abort).await?;
            Ok(Reply {
                answers: answer::compare(asks, &response),
                pause_until: response.pause_until,
            })
        })
    }

    fn open_pulls<'a>(
        &'a self,
        repository: &'a Repository,
        abort: CancellationToken,
    ) -> HostFuture<'a, Vec<OpenPull>> {
        Box::pin(async move {
            let response = self.send(query::open(repository), abort).await?;
            Ok(Reply {
                answers: answer::open(&response)?,
                pause_until: response.pause_until,
            })
        })
    }
}
