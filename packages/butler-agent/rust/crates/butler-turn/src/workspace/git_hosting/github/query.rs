//! The query texts. They are built from fixed pieces and numbered aliases;
//! every name, number and repository is a variable.

use serde_json::{Map, Value, json};

use super::super::{Repository, Target};

const FRAGMENT: &str = "fragment P on PullRequest{number title state isDraft headRefOid baseRefName closedAt updatedAt headRepository{nameWithOwner}}";
const RATE: &str = "rateLimit{remaining resetAt}";

/// The places of each repository's asks, in the order they first appear.
pub(super) fn grouped<T>(asks: &[(Repository, T)]) -> Vec<(&Repository, Vec<(usize, &T)>)> {
    let mut groups: Vec<(&Repository, Vec<(usize, &T)>)> = Vec::new();
    for (place, (repository, what)) in asks.iter().enumerate() {
        let key = repository.key();
        match groups.iter_mut().find(|(known, _)| known.key() == key) {
            Some((_, places)) => places.push((place, what)),
            None => groups.push((repository, vec![(place, what)])),
        }
    }
    groups
}

#[derive(Default)]
struct Builder {
    declarations: Vec<String>,
    variables: Map<String, Value>,
    blocks: String,
}

impl Builder {
    fn declare(&mut self, name: &str, kind: &str, value: Value) {
        self.declarations.push(format!("${name}:{kind}"));
        self.variables.insert(name.to_owned(), value);
    }

    /// Opens `r<index>:repository(…)`.
    fn repository(&mut self, index: usize, repository: &Repository) {
        let (owner, name) = (format!("o{index}"), format!("n{index}"));
        self.declare(&owner, "String!", json!(repository.owner));
        self.declare(&name, "String!", json!(repository.name));
        self.blocks.push_str(&format!(
            " r{index}:repository(owner:${owner},name:${name}){{"
        ));
    }

    fn finish(self) -> (String, Value) {
        let text = format!(
            "query({}){{{RATE}{}}}",
            self.declarations.join(","),
            self.blocks
        );
        (text, Value::Object(self.variables))
    }
}

fn pulls(place: usize) -> String {
    format!(
        " p{place}:pullRequests(headRefName:$h{place},first:20,orderBy:{{field:UPDATED_AT,direction:DESC}}){{nodes{{...P}}}}"
    )
}

pub(super) fn read(asks: &[(Repository, Target)]) -> (String, Value) {
    let mut query = Builder::default();
    let mut uses_fragment = false;
    for (index, (repository, targets)) in grouped(asks).into_iter().enumerate() {
        query.repository(index, repository);
        query
            .blocks
            .push_str("nameWithOwner defaultBranchRef{name}");
        let mut branches = String::new();
        for (place, target) in targets {
            match target {
                Target::Branch(name) => {
                    let (qualified, head) = (format!("b{place}"), format!("h{place}"));
                    let full = format!("refs/heads/{name}");
                    query.declare(&qualified, "String!", json!(full));
                    query.declare(&head, "String!", json!(name));
                    query.blocks.push_str(&format!(
                        " t{place}:ref(qualifiedName:${qualified}){{target{{oid}}}}"
                    ));
                    query.blocks.push_str(&pulls(place));
                    branches.push_str(&pulls(place));
                    uses_fragment = true;
                }
                Target::Commit(id) => {
                    let oid = format!("c{place}");
                    query.declare(&oid, "GitObjectID!", json!(id));
                    query.blocks.push_str(&format!(
                        " t{place}:object(oid:${oid}){{... on Commit{{oid associatedPullRequests(first:10){{nodes{{state}}}}}}}}"
                    ));
                }
                Target::Pull(number) => {
                    let variable = format!("p{place}");
                    query.declare(&variable, "Int!", json!(number));
                    query.blocks.push_str(&format!(
                        " t{place}:pullRequest(number:${variable}){{...P}}"
                    ));
                    uses_fragment = true;
                }
            }
        }
        if !branches.is_empty() {
            query.blocks.push_str(&format!(
                " parent{{nameWithOwner defaultBranchRef{{name}}{branches}}}"
            ));
        }
        query.blocks.push('}');
    }
    let (mut text, variables) = query.finish();
    if uses_fragment {
        text.push(' ');
        text.push_str(FRAGMENT);
    }
    (text, variables)
}

pub(super) fn compare(asks: &[(Repository, String)]) -> (String, Value) {
    let mut query = Builder::default();
    for (index, (repository, heads)) in grouped(asks).into_iter().enumerate() {
        query.repository(index, repository);
        query.blocks.push_str("defaultBranchRef{");
        for (place, head) in heads {
            let variable = format!("h{place}");
            query.declare(&variable, "String!", json!(head));
            query.blocks.push_str(&format!(
                " c{place}:compare(headRef:${variable}){{aheadBy}}"
            ));
        }
        query.blocks.push_str("}}");
    }
    query.finish()
}

pub(super) fn open(repository: &Repository) -> (String, Value) {
    let mut query = Builder::default();
    query.repository(0, repository);
    query.blocks.push_str(
        "nameWithOwner pullRequests(states:[OPEN],first:20,orderBy:{field:UPDATED_AT,direction:DESC}){nodes{number title}}}",
    );
    query.finish()
}
