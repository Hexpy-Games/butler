//! What the repository shows for each link, in at most four calls after the
//! refs, and what that means together with what the host answered.
use std::collections::{HashMap, HashSet};

use butler_canon::store::{GitLink as Link, GitLinkKind as Kind};
use tokio_util::sync::CancellationToken;

use super::refs::{Refs, commit_id, lines, unique};
use super::{GitLinks, LINE_LIMIT, Shown, State};
use crate::workspace::WorkspaceResult;
use crate::workspace::git_hosting::{Fact, ProjectFacts, PullState, rules};

/// How far back the default branch's own line is read.
const FIRST_PARENT_LIMIT: usize = 20_000;

/// What the calls found.
struct Found<'a> {
    refs: &'a Refs,
    /// Commits asked for by id that exist.
    existing: HashSet<String>,
    /// The default branch's ids that exist.
    default_ids: Vec<String>,
    /// The ids the walk outside the default branch started from.
    walked: HashSet<String>,
    /// Commits the default branch does not contain, with their parents when
    /// the host's answers need them.
    outside: HashMap<String, Vec<String>>,
    first_parents: HashSet<String>,
}

impl rules::Folder for Found<'_> {
    fn contained(&self, id: &str) -> bool {
        !self.default_ids.is_empty()
            && (self.default_ids.iter().any(|known| known == id)
                || (self.walked.contains(id) && !self.outside.contains_key(id)))
    }

    fn inside(&self, tip: &str, head: &str) -> Option<bool> {
        // Without a default branch the parents were not walked.
        if self.default_ids.is_empty() || !self.existing.contains(head) {
            return None;
        }
        let mut seen = HashSet::new();
        let mut next = vec![head];
        while let Some(id) = next.pop() {
            if id == tip {
                return Some(true);
            }
            for parent in self.outside.get(id).into_iter().flatten() {
                if seen.insert(parent) {
                    next.push(parent);
                }
            }
        }
        Some(false)
    }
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
            Kind::Commit | Kind::Pr => None,
        }
    }

    /// Whether `id` joined the default branch from a side line, which tells a
    /// finished branch from one that never had work of its own.
    fn beside(&self, id: &String) -> bool {
        self.first_parents.len() < FIRST_PARENT_LIMIT && !self.first_parents.contains(id)
    }

    /// What the folder alone says.
    fn classify(&self, mut link: Link) -> (Link, State) {
        use rules::Folder;
        let state = match (link.kind, self.head(&link).cloned()) {
            (Kind::Branch, Some(id)) if !self.existing.contains(&id) => State::Missing,
            (Kind::Branch, Some(id)) => {
                let contained = self.contained(&id);
                let merged = contained && (link.worked || self.beside(&id));
                link.worked |= merged || self.outside.contains_key(&id);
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
            (_, _) if !self.existing.contains(&link.name) => State::Missing,
            (_, _) if self.contained(&link.name) => State::Merged,
            (_, _) => State::Working,
        };
        (link, state)
    }

    /// The folder's answer, corrected by the host's.
    fn show(&self, link: Link, facts: Option<&ProjectFacts>) -> (Link, Shown) {
        let head = self.head(&link);
        let broken = head.is_some_and(|id| !self.existing.contains(id));
        let exists = head.is_some();
        let (mut link, slice) = self.classify(link);
        let shown = match facts.filter(|_| !broken).and_then(|facts| facts.of(&link)) {
            Some(Fact::Branch { tip, pulls, ahead }) => {
                link.worked |= *ahead == Some(true);
                if tip.is_some() {
                    link.pushed_tip.clone_from(tip);
                }
                let local = rules::LocalBranch {
                    slice,
                    exists,
                    local: self.refs.local.get(&link.name).map(String::as_str),
                };
                let (state, pull) =
                    rules::branch(&link, &local, self, tip.as_deref(), pulls, *ahead);
                Shown { state, pull }
            }
            Some(fact) => Shown {
                state: rules::commit(slice, fact),
                pull: None,
            },
            None => Shown {
                state: slice,
                pull: None,
            },
        };
        (link, shown)
    }
}

/// The heads of the pull requests that decide a linked branch.
fn pull_heads(links: &[Link], facts: Option<&ProjectFacts>) -> Vec<String> {
    let Some(facts) = facts else {
        return Vec::new();
    };
    links
        .iter()
        .filter(|link| link.kind == Kind::Branch)
        .filter_map(|link| match facts.of(link) {
            Some(Fact::Branch { tip, pulls, .. }) => {
                let linked_tip = link.linked_tip.as_deref();
                rules::applied(link.linked_at, linked_tip, tip.as_deref(), pulls)
            }
            _ => None,
        })
        .filter(|pull| matches!(pull.state, PullState::Merged | PullState::Closed))
        .map(|pull| pull.head.clone())
        .collect()
}

/// Tips of branches that are gone, linked commits, linked branches' refs and
/// the heads of their pull requests.
fn related(found: &Found<'_>, links: &[Link], facts: Option<&ProjectFacts>) -> Vec<String> {
    let refs = found.refs;
    let branches = links.iter().filter(|link| link.kind == Kind::Branch);
    let heads = pull_heads(links, facts);
    unique(
        links
            .iter()
            .filter_map(|link| match link.kind {
                Kind::Branch if found.head(link).is_none() => link.tip.as_ref(),
                Kind::Branch | Kind::Pr => None,
                Kind::Commit => Some(&link.name),
            })
            .chain(branches.flat_map(|link| {
                let local = refs.local.get(&link.name).into_iter();
                local.chain(refs.origin.get(&link.name))
            }))
            .chain(&heads),
    )
}

impl GitLinks {
    pub(super) async fn observe(
        &self,
        workspace: &str,
        refs: &Refs,
        mut links: Vec<Link>,
        facts: Option<&ProjectFacts>,
        abort: &CancellationToken,
    ) -> WorkspaceResult<Option<Vec<(Link, Shown)>>> {
        let mut found = Found {
            refs,
            existing: HashSet::new(),
            default_ids: Vec::new(),
            walked: HashSet::new(),
            outside: HashMap::new(),
            first_parents: HashSet::new(),
        };
        let related = related(&found, &links, facts);
        let check_pushed = facts.is_some()
            && !refs.origin.is_empty()
            && links
                .iter()
                .any(|link| link.kind == Kind::Commit && link.pushed_tip.is_none());
        let origin = unique(refs.origin.values().filter(|_| check_pushed));
        let asked = unique(related.iter().chain(&refs.default_ids).chain(&origin));
        if !asked.is_empty() {
            let Some(existing) = self.existing(workspace, &asked, abort).await? else {
                return Ok(None);
            };
            found.existing = existing;
        }
        let exists = |id: &&String| found.existing.contains(*id);
        found.default_ids = refs.default_ids.iter().filter(exists).cloned().collect();
        let origin: Vec<String> = origin.iter().filter(exists).cloned().collect();
        let present: Vec<String> = related.iter().filter(exists).cloned().collect();
        if !origin.is_empty()
            && !self
                .mark_pushed(workspace, &mut links, &found.existing, &origin, abort)
                .await?
        {
            return Ok(None);
        }
        if !found.default_ids.is_empty() && !present.is_empty() {
            let parents = facts.is_some();
            let Some(outside) = self
                .outside(workspace, &present, &found.default_ids, parents, abort)
                .await?
            else {
                return Ok(None);
            };
            found.outside = outside;
            found.walked = present.into_iter().collect();
        }
        if links.iter().any(|link| {
            use rules::Folder;
            !link.worked && found.head(link).is_some_and(|id| found.contained(id))
        }) {
            let Some(first_parents) = self
                .first_parents(workspace, &found.default_ids, abort)
                .await?
            else {
                return Ok(None);
            };
            found.first_parents = first_parents;
        }
        Ok(Some(
            links
                .into_iter()
                .map(|link| found.show(link, facts))
                .collect(),
        ))
    }

    /// Which of `ids` are commits that are there.
    async fn existing(
        &self,
        workspace: &str,
        ids: &[String],
        abort: &CancellationToken,
    ) -> WorkspaceResult<Option<HashSet<String>>> {
        let args = ["cat-file", "--batch-check"];
        let output = self.run(workspace, &args, lines(ids), abort).await?;
        Ok(output.map(|output| {
            output
                .lines()
                .filter_map(commit_id)
                .map(str::to_owned)
                .collect()
        }))
    }

    /// The default branch's own line.
    async fn first_parents(
        &self,
        workspace: &str,
        default_ids: &[String],
        abort: &CancellationToken,
    ) -> WorkspaceResult<Option<HashSet<String>>> {
        let limit = format!("--max-count={FIRST_PARENT_LIMIT}");
        let args = ["rev-list", "--first-parent", &limit, "--stdin"];
        let output = self
            .run(workspace, &args, lines(default_ids), abort)
            .await?;
        Ok(output.map(|output| output.lines().map(str::to_owned).collect()))
    }

    /// Commits reachable from `from` and not from `without`, one output line
    /// each; `None`: Git failed or the list was cut.
    async fn walk(
        &self,
        workspace: &str,
        options: &[&str],
        from: &[String],
        without: &[String],
        abort: &CancellationToken,
    ) -> WorkspaceResult<Option<String>> {
        let mut input = lines(from);
        for id in without {
            input.push_str(&format!("^{id}\n"));
        }
        let limit = format!("--max-count={LINE_LIMIT}");
        let mut args = vec!["rev-list", &limit];
        args.extend(options);
        args.push("--stdin");
        let output = self.run(workspace, &args, input, abort).await?;
        // A cut list would call open work merged.
        Ok(output.filter(|output| output.lines().count() < LINE_LIMIT))
    }

    async fn outside(
        &self,
        workspace: &str,
        from: &[String],
        default_ids: &[String],
        parents: bool,
        abort: &CancellationToken,
    ) -> WorkspaceResult<Option<HashMap<String, Vec<String>>>> {
        let options: &[&str] = if parents { &["--parents"] } else { &[] };
        let output = self
            .walk(workspace, options, from, default_ids, abort)
            .await?;
        Ok(output.map(|output| {
            output
                .lines()
                .map(|line| {
                    let mut ids = line.split(' ').map(str::to_owned);
                    (ids.next().unwrap_or_default(), ids.collect())
                })
                .collect()
        }))
    }

    /// A linked commit that an `origin` ref contains is pushed; `false`: Git
    /// could not answer.
    async fn mark_pushed(
        &self,
        workspace: &str,
        links: &mut [Link],
        existing: &HashSet<String>,
        origin: &[String],
        abort: &CancellationToken,
    ) -> WorkspaceResult<bool> {
        let unmarked = |link: &Link| {
            link.kind == Kind::Commit && link.pushed_tip.is_none() && existing.contains(&link.name)
        };
        let ids = unique(
            links
                .iter()
                .filter(|link| unmarked(link))
                .map(|link| &link.name),
        );
        if ids.is_empty() {
            return Ok(true);
        }
        let Some(output) = self.walk(workspace, &[], &ids, origin, abort).await? else {
            return Ok(false);
        };
        let unpushed: HashSet<&str> = output.lines().collect();
        for link in links.iter_mut().filter(|link| unmarked(link)) {
            if !unpushed.contains(link.name.as_str()) {
                link.pushed_tip = Some(link.name.clone());
            }
        }
        Ok(true)
    }
}
