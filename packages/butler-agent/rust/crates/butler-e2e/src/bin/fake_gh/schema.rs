//! The part of GitHub's schema the fake serves, and the checks GitHub makes
//! before it runs a query: unknown fields, arguments, fragments and variables.

use std::collections::HashSet;

use super::query::{Document, Input, Selection};

/// A field: the type it returns (empty for a scalar), its arguments and the
/// ones that must be given.
type Field = (
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
);

const PAGE: &[&str] = &[
    "first",
    "last",
    "orderBy",
    "states",
    "headRefName",
    "baseRefName",
];

fn scalar() -> Field {
    ("", &[], &[])
}

fn object(kind: &'static str) -> Field {
    (kind, &[], &[])
}

fn field(kind: &str, name: &str) -> Option<Field> {
    if name == "__typename" {
        return Some(scalar());
    }
    Some(match (kind, name) {
        ("Query", "rateLimit") => object("RateLimit"),
        ("Query", "repository") => ("Repository", &["owner", "name"], &["owner", "name"]),
        ("RateLimit", "remaining" | "resetAt" | "limit" | "cost" | "used")
        | ("Repository", "nameWithOwner" | "name" | "url" | "isFork")
        | ("Owner", "login")
        | ("Ref", "name" | "prefix")
        | ("Comparison", "aheadBy")
        | ("GitObject" | "Commit", "oid")
        | ("PullRequestConnection", "totalCount")
        | (
            "PullRequest",
            "number" | "title" | "state" | "isDraft" | "headRefName" | "headRefOid" | "baseRefName"
            | "closedAt" | "updatedAt" | "mergedAt" | "url",
        ) => scalar(),
        ("Repository", "owner") => object("Owner"),
        ("Repository", "parent") | ("PullRequest", "headRepository" | "repository") => {
            object("Repository")
        }
        ("Repository", "defaultBranchRef") => object("Ref"),
        ("Repository", "ref") => ("Ref", &["qualifiedName"], &["qualifiedName"]),
        ("Repository", "object") => ("GitObject", &["oid"], &["oid"]),
        ("Repository", "pullRequest") => ("PullRequest", &["number"], &["number"]),
        ("Repository", "pullRequests") => ("PullRequestConnection", PAGE, &[]),
        ("Ref", "target") => object("GitObject"),
        ("Ref", "compare") => ("Comparison", &["headRef"], &["headRef"]),
        ("Commit", "associatedPullRequests") => {
            ("PullRequestConnection", &["first", "last", "orderBy"], &[])
        }
        ("PullRequestConnection", "nodes") => object("PullRequest"),
        _ => return None,
    })
}

struct Check<'a> {
    document: &'a Document,
    used: HashSet<&'a str>,
    spread: HashSet<&'a str>,
}

impl<'a> Check<'a> {
    fn input(&mut self, input: &'a Input) -> Result<(), String> {
        match input {
            Input::Variable(name) => {
                if !self.document.variables.iter().any(|(v, _)| v == name) {
                    return Err(format!("variable ${name} is not declared"));
                }
                self.used.insert(name);
                Ok(())
            }
            Input::Literal(_) => Ok(()),
            Input::List(items) => items.iter().try_for_each(|item| self.input(item)),
            Input::Object(fields) => fields.iter().try_for_each(|(_, item)| self.input(item)),
        }
    }

    fn selections(&mut self, kind: &str, selections: &'a [Selection]) -> Result<(), String> {
        for selection in selections {
            match selection {
                Selection::Field {
                    name,
                    arguments,
                    selections,
                    ..
                } => {
                    let (returns, allowed, required) = field(kind, name)
                        .ok_or_else(|| format!("Field '{name}' doesn't exist on type '{kind}'"))?;
                    for (argument, input) in arguments {
                        if !allowed.contains(&argument.as_str()) {
                            return Err(format!("Field '{name}' doesn't accept '{argument}'"));
                        }
                        self.input(input)?;
                    }
                    if let Some(missing) = required
                        .iter()
                        .find(|r| !arguments.iter().any(|(a, _)| a == *r))
                    {
                        return Err(format!("Field '{name}' is missing '{missing}'"));
                    }
                    if returns.is_empty() != selections.is_empty() {
                        return Err(format!("Wrong selections on field '{name}'"));
                    }
                    self.selections(returns, selections)?;
                }
                Selection::Spread(name) => {
                    let fragment = self
                        .document
                        .fragments
                        .get(name)
                        .ok_or_else(|| format!("Fragment {name} is not defined"))?;
                    spreadable(kind, &fragment.on)?;
                    self.spread.insert(name);
                    self.selections(&fragment.on, &fragment.selections)?;
                }
                Selection::Inline { on, selections } => {
                    let on = on.as_deref().unwrap_or(kind);
                    spreadable(kind, on)?;
                    self.selections(on, selections)?;
                }
            }
        }
        Ok(())
    }
}

fn spreadable(kind: &str, on: &str) -> Result<(), String> {
    if kind == on || (kind == "GitObject" && on == "Commit") {
        Ok(())
    } else {
        Err(format!("A fragment on {on} can't be spread on {kind}"))
    }
}

pub(crate) fn check(document: &Document) -> Result<(), String> {
    let mut check = Check {
        document,
        used: HashSet::new(),
        spread: HashSet::new(),
    };
    check.selections("Query", &document.selections)?;
    if let Some((name, _)) = document
        .variables
        .iter()
        .find(|(name, _)| !check.used.contains(name.as_str()))
    {
        return Err(format!("Variable ${name} is declared but not used"));
    }
    if let Some(name) = document
        .fragments
        .keys()
        .find(|name| !check.spread.contains(name.as_str()))
    {
        return Err(format!("Fragment {name} was defined, but not used"));
    }
    Ok(())
}
