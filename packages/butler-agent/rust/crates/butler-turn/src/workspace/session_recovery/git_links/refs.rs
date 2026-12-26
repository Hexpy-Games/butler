//! Reads the output of the Git calls.
use std::collections::{HashMap, HashSet};

const ORIGIN_PREFIX: &str = "refs/remotes/origin/";
const TITLE_CHARS: usize = 200;

/// The local and `origin` branches of one `for-each-ref` output.
#[derive(Default)]
pub(super) struct Refs {
    pub(super) local: HashMap<String, String>,
    pub(super) origin: HashMap<String, String>,
    /// Branch names in output order, each once.
    pub(super) names: Vec<String>,
    pub(super) default_name: Option<String>,
    pub(super) default_ids: Vec<String>,
}

/// Reads `<id> <ref> <symref>` lines.
pub(super) fn parse_refs(output: &str) -> Refs {
    let mut refs = Refs::default();
    let mut origin_head = None;
    let mut seen = HashSet::new();
    for line in output.lines() {
        let mut fields = line.split(' ');
        let (Some(id), Some(name)) = (fields.next(), fields.next()) else {
            continue;
        };
        let (map, branch) = if let Some(branch) = name.strip_prefix("refs/heads/") {
            (&mut refs.local, branch)
        } else if let Some(branch) = name.strip_prefix(ORIGIN_PREFIX) {
            if branch == "HEAD" {
                origin_head = fields
                    .next()
                    .and_then(|target| target.strip_prefix(ORIGIN_PREFIX));
                continue;
            }
            (&mut refs.origin, branch)
        } else {
            continue;
        };
        map.insert(branch.to_owned(), id.to_owned());
        if seen.insert(branch) {
            refs.names.push(branch.to_owned());
        }
    }
    let default = origin_head
        .into_iter()
        .chain(["main", "master"])
        .find(|name| seen.contains(name));
    if let Some(name) = default {
        refs.default_ids = unique(
            refs.local
                .get(name)
                .into_iter()
                .chain(refs.origin.get(name)),
        );
        refs.default_name = Some(name.to_owned());
    }
    refs
}

/// The id of a `cat-file --batch-check` answer that names a commit.
pub(super) fn commit_id(answer: &str) -> Option<&str> {
    let mut fields = answer.split(' ');
    let id = fields.next()?;
    (fields.next() == Some("commit") && fields.next().is_some()).then_some(id)
}

/// Reads `<id> <subject>` lines.
pub(super) fn commit_titles(output: &str) -> Vec<(String, String)> {
    output
        .lines()
        .map(|line| {
            let (id, title) = line.split_once(' ').unwrap_or((line, ""));
            let title = title
                .chars()
                .filter(|character| !character.is_control())
                .take(TITLE_CHARS)
                .collect();
            (id.to_owned(), title)
        })
        .collect()
}

pub(super) fn unique<'a>(ids: impl Iterator<Item = &'a String>) -> Vec<String> {
    let mut seen = HashSet::new();
    ids.filter(|id| seen.insert(*id)).cloned().collect()
}

/// One id per line, as Git reads them from stdin.
pub(super) fn lines(ids: &[String]) -> String {
    format!("{}\n", ids.join("\n"))
}
