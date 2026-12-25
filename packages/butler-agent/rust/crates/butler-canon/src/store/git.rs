//! Local Git branches and commits linked to epics, with what was last seen of them.
use super::api::sql;
use super::*;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// The most links of one kind an epic holds.
pub const LIMIT: usize = 20;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Branch,
    Commit,
}
impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Branch => "branch",
            Self::Commit => "commit",
        }
    }
}

/// A stored link with what was last seen.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Link {
    pub epic_id: String,
    pub kind: Kind,
    #[serde(rename = "ref")]
    pub name: String,
    pub title: Option<String>,
    pub tip: Option<String>,
    pub worked: bool,
    pub pushed_tip: Option<String>,
}

/// A link of an epic write, resolved against the repository before it gets here.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct NewLink {
    #[serde(rename = "ref")]
    pub name: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub tip: Option<String>,
    #[serde(default)]
    pub pushed_tip: Option<String>,
    #[serde(default)]
    pub worked: bool,
}

pub fn of_epic(db: &Connection, epic: &str) -> Result<Vec<Link>> {
    links(db, sql::EPIC_GIT, epic)
}

pub fn of_project(db: &Connection, project: &str) -> Result<Vec<Link>> {
    links(db, sql::PROJECT_GIT, project)
}

fn links(db: &Connection, statement: &str, key: &str) -> Result<Vec<Link>> {
    Ok(db
        .prepare(statement)?
        .query_map([key], |row| {
            Ok(Link {
                epic_id: row.get(0)?,
                kind: if row.get::<_, String>(1)? == "branch" {
                    Kind::Branch
                } else {
                    Kind::Commit
                },
                name: row.get(2)?,
                title: row.get(3)?,
                tip: row.get(4)?,
                worked: row.get(5)?,
                pushed_tip: row.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// Replaces the epic's links of one kind; a link that stays keeps its row.
pub(in crate::store) fn assign(
    tx: &Transaction<'_>,
    ctx: &Context,
    epic_id: &str,
    kind: Kind,
    links: &[NewLink],
) -> Result<()> {
    if links.len() > LIMIT {
        return Err(Error::Invalid("too many git links"));
    }
    let mut names = HashSet::new();
    for link in links {
        if link.name.is_empty() || !names.insert(link.name.as_str()) {
            return Err(Error::Invalid("git link is empty or repeated"));
        }
    }
    let stored: HashSet<String> = of_epic(tx, epic_id)?
        .into_iter()
        .filter(|link| link.kind == kind)
        .map(|link| link.name)
        .collect();
    let listed = json!(links.iter().map(|link| &link.name).collect::<Vec<_>>());
    tx.execute(
        sql::UNLINK_GIT,
        params![epic_id, kind.as_str(), listed.to_string()],
    )?;
    for link in links.iter().filter(|link| !stored.contains(&link.name)) {
        if link.tip.is_none() {
            return Err(Error::Invalid("git link is not resolved"));
        }
        tx.execute(
            sql::LINK_GIT,
            params![
                epic_id,
                kind.as_str(),
                link.name,
                link.title,
                link.tip,
                link.worked,
                link.pushed_tip,
                ctx.now,
                ctx.actor.to_string()
            ],
        )?;
    }
    Ok(())
}

/// Replaces the given kinds of an existing epic and bumps its revision once.
pub(in crate::store) fn replace(
    tx: &Transaction<'_>,
    ctx: &Context,
    epic: &Value,
    branches: Option<&[NewLink]>,
    commits: Option<&[NewLink]>,
) -> Result<()> {
    let id = text(epic, "id")?;
    for (kind, links) in [(Kind::Branch, branches), (Kind::Commit, commits)] {
        if let Some(links) = links {
            assign(tx, ctx, id, kind, links)?;
        }
    }
    let rev = epic["revision"]
        .as_i64()
        .ok_or(Error::Invalid("revision"))?;
    tx.execute(sql::BUMP_EPIC, params![id, ctx.now, rev])?;
    event(tx, ctx, "work", id, rev + 1, "git")
}

/// Stores what Git showed; not a change of the epic.
pub fn observed(tx: &Transaction<'_>, links: &[Link]) -> Result<()> {
    for link in links {
        tx.execute(
            sql::OBSERVE_GIT,
            params![
                link.epic_id,
                link.kind.as_str(),
                link.name,
                link.tip,
                link.worked,
                link.pushed_tip
            ],
        )?;
    }
    Ok(())
}

/// Adds `git` (names only) to the epics that have links.
pub fn attach(db: &Connection, epics: &mut [Value]) -> Result<()> {
    let ids = json!(epics.iter().map(|epic| &epic["id"]).collect::<Vec<_>>()).to_string();
    let mut found = HashMap::<String, Vec<Value>>::new();
    for row in rows(db, sql::ATTACHED_GIT, [ids])? {
        found
            .entry(text(&row, "epic_id")?.to_owned())
            .or_default()
            .push(json!({"kind":row["kind"],"repo":row["repo"],"ref":row["ref"]}));
    }
    for epic in epics {
        if let Some(links) = epic["id"].as_str().and_then(|id| found.remove(id)) {
            epic["git"] = Value::Array(links);
        }
    }
    Ok(())
}
