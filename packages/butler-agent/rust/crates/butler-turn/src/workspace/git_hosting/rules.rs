//! What a link's state is, from what the folder shows and what the host
//! answered.

use butler_canon::store::GitLink as Link;

use super::{Fact, Failure, Pull, PullState};
use crate::workspace::GitLinkState as State;

/// What the folder knows about commits.
pub(in crate::workspace) trait Folder {
    /// Whether the default branch contains `id`.
    fn contained(&self, id: &str) -> bool;
    /// Whether `tip` is part of `head`; `None`: the folder cannot tell.
    fn inside(&self, tip: &str, head: &str) -> Option<bool>;
}

/// What the folder alone says about a linked branch.
pub(in crate::workspace) struct LocalBranch<'a> {
    pub(in crate::workspace) slice: State,
    pub(in crate::workspace) exists: bool,
    /// The local branch's tip.
    pub(in crate::workspace) local: Option<&'a str>,
}

/// The pull request that speaks for a linked branch, given the branch's `tip`
/// on the host: an open one always, a finished one only while it is about this
/// branch's work.
pub(in crate::workspace) fn applied<'a>(
    linked_at: i64,
    linked_tip: Option<&str>,
    tip: Option<&str>,
    pulls: &'a [Pull],
) -> Option<&'a Pull> {
    let rank = |pull: &Pull| match pull.state {
        PullState::Open | PullState::Draft => 0,
        PullState::Merged => 1,
        PullState::Closed => 2,
    };
    pulls
        .iter()
        .filter(|pull| {
            rank(pull) == 0
                || match tip {
                    Some(tip) => tip == pull.head,
                    None => {
                        pull.closed_at.is_some_and(|closed| closed > linked_at)
                            || linked_tip == Some(pull.head.as_str())
                    }
                }
        })
        .min_by_key(|pull| (rank(pull), std::cmp::Reverse(pull.updated_at)))
}

/// A branch with the host's answer. `link` already carries what the answer
/// added to `worked` and `pushed_tip`.
pub(in crate::workspace) fn branch(
    link: &Link,
    local: &LocalBranch<'_>,
    folder: &dyn Folder,
    tip: Option<&str>,
    pulls: &[Pull],
    ahead: Option<bool>,
) -> (State, Option<Pull>) {
    if let Some(pull) = applied(link.linked_at, link.linked_tip.as_deref(), tip, pulls) {
        let state = match pull.state {
            PullState::Open => State::Open,
            PullState::Draft => State::Draft,
            PullState::Merged => {
                let moved_on = local.local.is_some_and(|own| {
                    !folder.contained(own) && folder.inside(own, &pull.head) == Some(false)
                });
                if moved_on {
                    State::Working
                } else {
                    State::Merged
                }
            }
            PullState::Closed if folder.contained(&pull.head) || ahead == Some(false) => {
                State::Merged
            }
            PullState::Closed => State::Closed,
        };
        return (state, Some(pull.clone()));
    }
    let pushed = tip.or(link.pushed_tip.as_deref());
    let unmerged = tip.is_some_and(|tip| !folder.contained(tip)) && ahead == Some(true);
    let landed =
        ahead == Some(false) && link.worked && local.local.is_none_or(|own| Some(own) == pushed);
    let state = if unmerged {
        State::Working
    } else if local.slice == State::Merged || landed {
        State::Merged
    } else if tip.is_some() || local.exists {
        State::Working
    } else {
        State::Missing
    };
    (state, None)
}

/// A commit with the host's answer.
pub(in crate::workspace) fn commit(slice: State, fact: &Fact) -> State {
    match fact {
        _ if slice == State::Merged => State::Merged,
        Fact::Commit {
            merged_pull, ahead, ..
        } if *merged_pull || *ahead == Some(false) => State::Merged,
        Fact::Commit { exists: true, .. } => State::Working,
        _ => slice,
    }
}

/// A linked pull request; `None`: not asked yet, and about to be.
pub fn pull_link(
    fact: Option<&Fact>,
    no_access: bool,
    unasked: bool,
    problem: Option<Failure>,
) -> (Option<State>, Option<Pull>) {
    if no_access {
        return (Some(State::NoAccess), None);
    }
    match fact {
        Some(Fact::Pull(Some(pull))) => {
            let state = match pull.state {
                PullState::Open => State::Open,
                PullState::Draft => State::Draft,
                PullState::Merged => State::Merged,
                PullState::Closed => State::Closed,
            };
            (Some(state), Some(pull.clone()))
        }
        Some(Fact::Pull(None)) => (Some(State::Missing), None),
        _ if unasked && problem.is_none() => (None, None),
        _ => (Some(State::Unknown), None),
    }
}
