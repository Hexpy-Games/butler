//! The held answers as one request of a project sees them.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use butler_canon::store::{GitLink as Link, GitLinkKind as Kind};

use super::{Fact, GitHosting, Key, Repository, Target};
use crate::workspace::git_hosting::pull_number;

/// The answers that apply to one request of a project.
#[derive(Clone)]
pub struct ProjectFacts {
    generation: u64,
    origin: Option<Repository>,
    facts: Arc<HashMap<Key, Fact>>,
    invisible: Arc<HashSet<String>>,
    tried: Arc<HashSet<Key>>,
}

impl ProjectFacts {
    /// Equal stamps mean equal facts.
    pub(in crate::workspace) fn stamp(&self) -> (u64, Option<String>) {
        (self.generation, self.origin.as_ref().map(Repository::key))
    }

    /// The answer about a linked branch or commit of `origin`.
    pub(in crate::workspace) fn of(&self, link: &Link) -> Option<&Fact> {
        let target = match link.kind {
            Kind::Branch => Target::Branch(link.name.clone()),
            Kind::Commit => Target::Commit(link.name.clone()),
            Kind::Pr => return None,
        };
        self.facts.get(&(self.origin.as_ref()?.key(), target))
    }

    /// The answer about a linked pull request, whether its repository is not
    /// visible, and whether it has been asked about.
    pub fn pull(&self, link: &Link) -> (Option<&Fact>, bool, bool) {
        let Some(repository) = Repository::from_display(&link.repo) else {
            return (None, false, false);
        };
        let repository = repository.key();
        let no_access = self.invisible.contains(&repository);
        let Some(number) = pull_number(&link.name) else {
            return (None, no_access, false);
        };
        let key = (repository, Target::Pull(number));
        (self.facts.get(&key), no_access, self.tried.contains(&key))
    }
}

impl GitHosting {
    /// The answers held for a project whose folder's `origin` is given.
    pub fn facts(&self, project: &str, origin: Option<Repository>) -> ProjectFacts {
        let state = self.inner.state.lock();
        let held = state.projects.get(project);
        ProjectFacts {
            generation: held.map_or(0, |held| held.generation),
            origin,
            facts: held.map(|held| held.facts.clone()).unwrap_or_default(),
            invisible: held.map(|held| held.invisible.clone()).unwrap_or_default(),
            tried: held.map(|held| held.tried.clone()).unwrap_or_default(),
        }
    }
}
