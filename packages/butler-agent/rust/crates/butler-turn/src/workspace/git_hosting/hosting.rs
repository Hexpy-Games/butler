//! The answers of the hosts, per project and in memory, and the one gate
//! before a host is asked.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::github::GitHub;
use super::{Answer, Fact, Failure, Host, OpenPull, Reply, Repository, Target};
use crate::workspace::{Commands, refresh_cli_search_path};

mod facts;
mod refresh;
pub use facts::ProjectFacts;
use refresh::Lane;

/// How long a list of open pull requests is reused.
const OPEN_AGE: Duration = Duration::from_secs(10);

/// A repository's key and what is asked about in it.
type Key = (String, Target);

#[derive(Default)]
struct Project {
    generation: u64,
    facts: Arc<HashMap<Key, Fact>>,
    invisible: Arc<HashSet<String>>,
    /// When each target was last chosen.
    asked: HashMap<Key, u64>,
    /// The targets a finished request was about.
    tried: Arc<HashSet<Key>>,
    problem: Option<Failure>,
}

#[derive(Default)]
struct State {
    /// Cancelled, and replaced, when the setting goes off.
    period: CancellationToken,
    counter: u64,
    projects: HashMap<String, Project>,
    paused: HashMap<&'static str, Instant>,
    open: HashMap<String, (Instant, Vec<OpenPull>)>,
    reread_search_path: bool,
}

impl State {
    fn switch_off(&mut self) {
        self.period.cancel();
        self.period = CancellationToken::new();
        self.projects.clear();
        self.open.clear();
        self.reread_search_path = true;
    }
}

struct Inner {
    hosts: Vec<Box<dyn Host>>,
    state: Mutex<State>,
    lanes: Mutex<HashMap<String, Arc<tokio::sync::Mutex<Lane>>>>,
}

/// Owns the hosts and what they answered.
#[derive(Clone)]
pub struct GitHosting {
    inner: Arc<Inner>,
}

/// `work`, unless the setting goes off first.
async fn until_cancelled<T>(
    period: &CancellationToken,
    work: impl Future<Output = T>,
) -> Option<T> {
    tokio::select! {
        biased;
        () = period.cancelled() => None,
        done = work => Some(done),
    }
}

impl GitHosting {
    pub(in crate::workspace) fn new(
        commands: Commands,
        host_environment: Arc<HashMap<String, String>>,
        butler_data: PathBuf,
    ) -> Self {
        let github = GitHub::new(commands, host_environment, butler_data);
        Self {
            inner: Arc::new(Inner {
                hosts: vec![Box::new(github)],
                state: Mutex::default(),
                lanes: Mutex::default(),
            }),
        }
    }

    /// The repository a remote URL names, when a host knows it.
    pub fn parse_remote(&self, url: &str) -> Option<Repository> {
        self.inner
            .hosts
            .iter()
            .find_map(|host| host.parse_remote(url))
    }

    /// The pull request an address or stored link names.
    pub fn parse_pull(&self, text: &str) -> Option<(Repository, u64)> {
        self.inner
            .hosts
            .iter()
            .find_map(|host| host.parse_pull(text))
    }

    /// The time the setting stays on: take it before reading the setting. It
    /// is cancelled when the setting goes off.
    pub fn period(&self) -> CancellationToken {
        self.inner.state.lock().period.clone()
    }

    /// The setting is off: work under way stops and nothing learned is kept.
    pub fn disable(&self) {
        self.inner.state.lock().switch_off();
    }

    /// [`GitHosting::disable`] by a request that read the setting as off,
    /// unless `period`, taken before that read, has already ended.
    pub fn disable_period(&self, period: &CancellationToken) {
        let mut state = self.inner.state.lock();
        if !period.is_cancelled() {
            state.switch_off();
        }
    }

    /// Why the last request for a project failed.
    pub fn problem(&self, project: &str) -> Option<Failure> {
        self.inner.state.lock().projects.get(project)?.problem
    }

    /// A request for the project succeeded, or nothing is left to ask.
    pub fn clear_problem(&self, project: &str, period: &CancellationToken) {
        let mut state = self.inner.state.lock();
        if !period.is_cancelled()
            && let Some(held) = state.projects.get_mut(project)
        {
            held.problem = None;
        }
    }

    /// Passed before every request: finds the program again after a
    /// switch-off, and refuses while the host asked to be left alone.
    async fn gate(&self, host: &dyn Host, period: &CancellationToken) -> Result<(), Failure> {
        let reread = self.inner.state.lock().reread_search_path;
        if reread {
            refresh_cli_search_path().await;
            let mut state = self.inner.state.lock();
            if !period.is_cancelled() {
                state.reread_search_path = false;
            }
        }
        match self.inner.state.lock().paused.get(host.name()) {
            Some(&until) if until > Instant::now() => Err(Failure::Limited { until }),
            _ => Ok(()),
        }
    }

    /// Notes a pause the host asked for.
    fn settle<T>(&self, host: &dyn Host, reply: Result<Reply<T>, Failure>) -> Result<T, Failure> {
        let pause = match &reply {
            Ok(reply) => reply.pause_until,
            Err(Failure::Limited { until }) => Some(*until),
            Err(_) => None,
        };
        if let Some(until) = pause {
            self.inner.state.lock().paused.insert(host.name(), until);
        }
        reply.map(|reply| reply.answers)
    }

    /// Looks pull requests up to link them, with one read per host.
    pub async fn lookup(
        &self,
        project: &str,
        pulls: &[(Repository, u64)],
        period: &CancellationToken,
    ) -> Result<Vec<Option<Answer>>, Failure> {
        let run = period.child_token();
        let _stop = run.clone().drop_guard();
        let found = until_cancelled(period, self.read_pulls(pulls, period, run))
            .await
            .ok_or(Failure::Unavailable)??;
        self.clear_problem(project, period);
        Ok(found)
    }

    async fn read_pulls(
        &self,
        pulls: &[(Repository, u64)],
        period: &CancellationToken,
        run: CancellationToken,
    ) -> Result<Vec<Option<Answer>>, Failure> {
        let mut found = vec![None; pulls.len()];
        for host in &self.inner.hosts {
            let (places, targets): (Vec<usize>, Vec<(Repository, Target)>) = pulls
                .iter()
                .enumerate()
                .filter(|(_, (repository, _))| repository.host == host.name())
                .map(|(place, (repository, number))| {
                    (place, (repository.clone(), Target::Pull(*number)))
                })
                .unzip();
            if targets.is_empty() {
                continue;
            }
            self.gate(host.as_ref(), period).await?;
            let reply = host.read(&targets, run.clone()).await;
            for (place, answer) in places.into_iter().zip(self.settle(host.as_ref(), reply)?) {
                if let Some(slot) = found.get_mut(place) {
                    *slot = answer;
                }
            }
        }
        Ok(found)
    }

    /// The recently updated open pull requests of a repository.
    pub async fn open_pulls(
        &self,
        project: &str,
        repository: &Repository,
        period: &CancellationToken,
    ) -> Result<Vec<OpenPull>, Failure> {
        let Some(host) = self
            .inner
            .hosts
            .iter()
            .find(|host| host.name() == repository.host)
        else {
            return Ok(Vec::new());
        };
        let key = repository.key();
        if let Some((at, pulls)) = self.inner.state.lock().open.get(&key)
            && at.elapsed() < OPEN_AGE
        {
            return Ok(pulls.clone());
        }
        let run = period.child_token();
        let _stop = run.clone().drop_guard();
        let pulls = until_cancelled(period, async {
            self.gate(host.as_ref(), period).await?;
            let reply = host.open_pulls(repository, run).await;
            self.settle(host.as_ref(), reply)
        })
        .await
        .ok_or(Failure::Unavailable)??;
        {
            let mut state = self.inner.state.lock();
            if !period.is_cancelled() {
                state.open.insert(key, (Instant::now(), pulls.clone()));
            }
        }
        self.clear_problem(project, period);
        Ok(pulls)
    }
}
