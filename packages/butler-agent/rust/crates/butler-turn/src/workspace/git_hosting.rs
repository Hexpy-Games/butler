//! What a repository's host knows about linked branches, commits and pull
//! requests. Held in memory only, and asked only for a request that wants it.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;

use butler_canon::store::{GitLink as Link, GitLinkKind as Kind};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

mod github;
mod hosting;
pub(super) mod rules;
pub use hosting::{GitHosting, ProjectFacts};
pub use rules::pull_link;

const TITLE_CHARS: usize = 200;

/// A repository on a host, in the spelling it was given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repository {
    pub host: String,
    pub owner: String,
    pub name: String,
}

impl Repository {
    /// What two spellings of one repository share.
    pub fn key(&self) -> String {
        self.display().to_lowercase()
    }

    /// `host/owner/name`, as a link stores it.
    pub fn display(&self) -> String {
        format!("{}/{}/{}", self.host, self.owner, self.name)
    }

    /// Reads [`Repository::display`] back.
    pub fn from_display(text: &str) -> Option<Self> {
        let mut parts = text.split('/');
        let repository = Self {
            host: parts.next()?.to_owned(),
            owner: parts.next()?.to_owned(),
            name: parts.next()?.to_owned(),
        };
        parts.next().is_none().then_some(repository)
    }
}

/// Where a pull request stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PullState {
    Open,
    Draft,
    Merged,
    Closed,
}

/// A pull request as the host described it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pull {
    pub number: u64,
    /// `host/owner/name` of the repository it belongs to.
    pub repository: String,
    pub title: String,
    pub state: PullState,
    pub head: String,
    pub base: String,
    pub head_repository: Option<String>,
    pub closed_at: Option<i64>,
    pub updated_at: i64,
    /// Its base is not the default branch of its repository.
    pub off_default: bool,
}

/// An open pull request that can be linked.
#[derive(Clone, Debug)]
pub struct OpenPull {
    pub number: u64,
    pub repository: String,
    pub title: String,
}

/// What can be asked about in a repository.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Branch(String),
    Commit(String),
    Pull(u64),
}

/// What the host said about a [`Target`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fact {
    Branch {
        tip: Option<String>,
        pulls: Vec<Pull>,
        /// Whether the compared head has commits the default branch lacks.
        ahead: Option<bool>,
    },
    Commit {
        exists: bool,
        merged_pull: bool,
        ahead: Option<bool>,
    },
    Pull(Option<Pull>),
}

/// The answer about one target.
#[derive(Clone, Debug)]
pub enum Answer {
    Fact(Fact),
    /// The repository is not visible to the user.
    NoAccess,
}

/// What a comparison of one head with the default branch said.
#[derive(Clone, Copy, Debug)]
enum Compared {
    /// Whether it has commits the default branch lacks; `None`: it cannot be
    /// compared.
    Ahead(Option<bool>),
    /// Nothing was learned about it.
    NoAnswer,
}

/// Why the host gave no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    NotInstalled,
    SignedOut,
    Limited { until: Instant },
    Unavailable,
}

impl Failure {
    /// Its name on the wire.
    pub fn code(self) -> &'static str {
        match self {
            Self::NotInstalled => "not_installed",
            Self::SignedOut => "signed_out",
            Self::Limited { .. } => "limited",
            Self::Unavailable => "unavailable",
        }
    }
}

/// What one request brought back.
struct Reply<T> {
    answers: T,
    /// Ask this host nothing more until then.
    pause_until: Option<Instant>,
}

type HostFuture<'a, T> = Pin<Box<dyn Future<Output = Result<Reply<T>, Failure>> + Send + 'a>>;

/// One hosting service. Each asynchronous call is exactly one request.
trait Host: Send + Sync + 'static {
    /// The host name its repositories carry.
    fn name(&self) -> &'static str;
    /// The repository a remote URL names.
    fn parse_remote(&self, url: &str) -> Option<Repository>;
    /// The pull request a pasted address or a stored link names.
    fn parse_pull(&self, text: &str) -> Option<(Repository, u64)>;
    /// One answer per ask; `None`: nothing was learned about it.
    fn read<'a>(
        &'a self,
        asks: &'a [(Repository, Target)],
        abort: CancellationToken,
    ) -> HostFuture<'a, Vec<Option<Answer>>>;
    /// How each head stands to its repository's default branch.
    fn compare<'a>(
        &'a self,
        asks: &'a [(Repository, String)],
        abort: CancellationToken,
    ) -> HostFuture<'a, Vec<Compared>>;
    /// The recently updated open pull requests.
    fn open_pulls<'a>(
        &'a self,
        repository: &'a Repository,
        abort: CancellationToken,
    ) -> HostFuture<'a, Vec<OpenPull>>;
}

/// A linked name that may be sent to its host.
#[derive(Clone, Debug)]
pub struct Ask {
    repository: Repository,
    target: Target,
    linked_at: i64,
    linked_tip: Option<String>,
    pushed_tip: Option<String>,
}

/// The links that can be asked about, in the order given. A branch or commit
/// needs `origin` to be on a host and to have been pushed there: a name that
/// exists only locally is never sent.
pub fn asks(
    links: &[Link],
    origin: Option<&Repository>,
    origin_tips: &HashMap<String, String>,
) -> Vec<Ask> {
    links
        .iter()
        .filter_map(|link| {
            let (repository, target, pushed_tip) = match link.kind {
                Kind::Pr => (
                    Repository::from_display(&link.repo)?,
                    Target::Pull(pull_number(&link.name)?),
                    None,
                ),
                Kind::Branch => {
                    let pushed = origin_tips.get(&link.name).or(link.pushed_tip.as_ref())?;
                    let target = Target::Branch(link.name.clone());
                    (origin?.clone(), target, Some(pushed.clone()))
                }
                Kind::Commit => {
                    let pushed = link.pushed_tip.clone()?;
                    let target = Target::Commit(link.name.clone());
                    (origin?.clone(), target, Some(pushed))
                }
            };
            Some(Ask {
                repository,
                target,
                linked_at: link.linked_at,
                linked_tip: link.linked_tip.clone(),
                pushed_tip,
            })
        })
        .collect()
}

/// A pull request number as written.
pub fn pull_number(text: &str) -> Option<u64> {
    let digits = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let number: i32 = text.parse().ok().filter(|_| digits)?;
    u64::try_from(number).ok().filter(|number| *number > 0)
}

/// A title someone else wrote, safe to show: no control or direction
/// characters, and not too long.
pub(super) fn clean_title(title: &str) -> String {
    title
        .chars()
        .filter(|character| {
            !character.is_control()
                && !matches!(
                    character,
                    '\u{200B}'..='\u{200F}'
                        | '\u{202A}'..='\u{202E}'
                        | '\u{2060}'..='\u{2069}'
                        | '\u{FEFF}'
                )
        })
        .take(TITLE_CHARS)
        .collect()
}
