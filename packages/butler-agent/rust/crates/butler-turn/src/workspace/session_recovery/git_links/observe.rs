//! What the repository shows for each link, in at most three calls after the
//! refs.
use std::collections::HashSet;

use butler_canon::store::{GitLink as Link, GitLinkKind as Kind};
use tokio_util::sync::CancellationToken;

use super::refs::{Refs, commit_id, lines, unique};
use super::{GitLinks, LINE_LIMIT, State};
use crate::workspace::WorkspaceResult;

/// How far back the default branch's own line is read.
const FIRST_PARENT_LIMIT: usize = 20_000;

/// What the calls found.
struct Found<'a> {
    refs: &'a Refs,
    /// Commits asked for by id that exist.
    existing: HashSet<String>,
    /// Commits the default branch does not contain.
    outside: HashSet<String>,
    first_parents: HashSet<String>,
}

impl Found<'_> {
    /// The id a present branch points to.
    fn head(&self, link: &Link) -> Option<&String> {
        match link.kind {
            Kind::Branch => self
                .refs
                .local
                .get(&link.name)
                .or_else(|| self.refs.origin.get(&link.name)),
            Kind::Commit => None,
        }
    }

    fn contained(&self, id: &String) -> bool {
        !self.refs.default_ids.is_empty() && !self.outside.contains(id)
    }

    /// Whether `id` joined the default branch from a side line, which tells a
    /// finished branch from one that never had work of its own.
    fn beside(&self, id: &String) -> bool {
        self.first_parents.len() < FIRST_PARENT_LIMIT && !self.first_parents.contains(id)
    }

    fn classify(&self, mut link: Link) -> (Link, State) {
        let state = match (link.kind, self.head(&link).cloned()) {
            (Kind::Branch, Some(id)) => {
                let contained = self.contained(&id);
                let merged = contained && (link.worked || self.beside(&id));
                link.worked |= merged || self.outside.contains(&id);
                link.pushed_tip = self
                    .refs
                    .origin
                    .get(&link.name)
                    .cloned()
                    .or(link.pushed_tip);
                link.tip = Some(id);
                if merged {
                    State::Merged
                } else {
                    State::Working
                }
            }
            (Kind::Branch, None) => {
                let tip = link.tip.as_ref().filter(|tip| self.existing.contains(*tip));
                if link.worked && tip.is_some_and(|tip| self.contained(tip)) {
                    State::Merged
                } else {
                    State::Missing
                }
            }
            (Kind::Commit, _) if !self.existing.contains(&link.name) => State::Missing,
            (Kind::Commit, _) if self.contained(&link.name) => State::Merged,
            (Kind::Commit, _) => State::Working,
        };
        (link, state)
    }
}

impl GitLinks {
    pub(super) async fn observe(
        &self,
        workspace: &str,
        refs: &Refs,
        links: Vec<Link>,
        abort: &CancellationToken,
    ) -> WorkspaceResult<Option<Vec<(Link, State)>>> {
        let mut found = Found {
            refs,
            existing: HashSet::new(),
            outside: HashSet::new(),
            first_parents: HashSet::new(),
        };
        // Tips of branches that are gone, and linked commits.
        let asked = unique(links.iter().filter_map(|link| match link.kind {
            Kind::Branch if found.head(link).is_none() => link.tip.as_ref(),
            Kind::Branch => None,
            Kind::Commit => Some(&link.name),
        }));
        if !asked.is_empty() {
            let args = ["cat-file", "--batch-check"];
            let Some(output) = self.run(workspace, &args, lines(&asked), abort).await? else {
                return Ok(None);
            };
            found.existing = output
                .lines()
                .filter_map(commit_id)
                .map(str::to_owned)
                .collect();
        }
        let heads = links.iter().filter_map(|link| found.head(link));
        let present = unique(heads.chain(&found.existing));
        if !refs.default_ids.is_empty() && !present.is_empty() {
            let mut input = lines(&present);
            for id in &refs.default_ids {
                input.push_str(&format!("^{id}\n"));
            }
            let limit = format!("--max-count={LINE_LIMIT}");
            let args = ["rev-list", &limit, "--stdin"];
            let Some(output) = self.run(workspace, &args, input, abort).await? else {
                return Ok(None);
            };
            // A cut list would call open work merged.
            if output.lines().count() >= LINE_LIMIT {
                return Ok(None);
            }
            found.outside = output.lines().map(str::to_owned).collect();
        }
        if links
            .iter()
            .any(|link| !link.worked && found.head(link).is_some_and(|id| found.contained(id)))
        {
            let limit = format!("--max-count={FIRST_PARENT_LIMIT}");
            let args = ["rev-list", "--first-parent", &limit, "--stdin"];
            let input = lines(&refs.default_ids);
            let Some(output) = self.run(workspace, &args, input, abort).await? else {
                return Ok(None);
            };
            found.first_parents = output.lines().map(str::to_owned).collect();
        }
        Ok(Some(
            links.into_iter().map(|link| found.classify(link)).collect(),
        ))
    }
}
