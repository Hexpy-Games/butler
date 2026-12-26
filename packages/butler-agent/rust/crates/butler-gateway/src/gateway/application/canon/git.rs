//! Git links of a project's epics: their state, what can be linked, and the
//! check of new links against the project folder.
use super::super::*;
use butler_canon::store::{GIT_LINK_LIMIT as LIMIT, GitLink as Link, GitLinkKind as Kind};
use butler_turn::workspace::{GitLinkState, ResolvedGitLinks};
use rusqlite::{OptionalExtension, params};
use serde_json::json;
use std::time::Duration;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// Bounds all Git work of one request, the wait for the project's turn included.
const GIT_TIMEOUT: Duration = Duration::from_secs(3);
const KINDS: [(&str, Kind); 2] = [("branches", Kind::Branch), ("commits", Kind::Commit)];

pub(in crate::gateway::application) async fn states(
    app: &AppApplication,
    project: String,
) -> Result<Value, GatewayApplicationError> {
    let workspace = workspace(app, &project).await?;
    let mut links = app.dependencies.canon.git_links(project.clone()).await?;
    if links.is_empty() {
        return Ok(json!({"links":[]}));
    }
    let cancel = CancellationToken::new();
    let _cancel = cancel.clone().drop_guard();
    let answered = tokio::time::timeout(GIT_TIMEOUT, async {
        let _turn = app
            .canon_projection_locks
            .acquire(format!("git:{project}"))
            .await;
        links = app.dependencies.canon.git_links(project.clone()).await?;
        observe(app, workspace, &links, cancel).await
    })
    .await;
    let states = match answered {
        Ok(states) => states?,
        Err(_) => None,
    };
    let listed: Vec<Value> = match states {
        Some(states) => states
            .iter()
            .map(|(link, state)| entry(link, &json!(state)))
            .collect(),
        None => links
            .iter()
            .map(|link| entry(link, &json!("unknown")))
            .collect(),
    };
    Ok(json!({"links":listed}))
}

/// Asks Git and stores what changed.
async fn observe(
    app: &AppApplication,
    workspace: String,
    links: &[Link],
    cancel: CancellationToken,
) -> Result<Option<Vec<(Link, GitLinkState)>>, GatewayApplicationError> {
    let answer = app
        .dependencies
        .session_workspaces
        .git_link_states(workspace, links.to_vec(), cancel)
        .await;
    let Ok(Some(states)) = answer else {
        return Ok(None);
    };
    let changed = states
        .iter()
        .zip(links)
        .filter(|((seen, _), stored)| seen != *stored)
        .map(|((seen, _), _)| seen.clone())
        .collect();
    app.dependencies.canon.git_observed(changed).await?;
    Ok(Some(states))
}

fn entry(link: &Link, state: &Value) -> Value {
    json!({"epic_id":link.epic_id,"kind":link.kind,"repo":"","ref":link.name,
        "title":link.title,"state":state})
}

pub(in crate::gateway::application) async fn candidates(
    app: &AppApplication,
    project: String,
) -> Result<Value, GatewayApplicationError> {
    let workspace = workspace(app, &project).await?;
    let cancel = CancellationToken::new();
    let _cancel = cancel.clone().drop_guard();
    let answered = tokio::time::timeout(GIT_TIMEOUT, async {
        let _turn = app
            .canon_projection_locks
            .acquire(format!("git:{project}"))
            .await;
        app.dependencies
            .session_workspaces
            .git_link_candidates(workspace, cancel)
            .await
    })
    .await;
    let Ok(Ok(Some(candidates))) = answered else {
        return Err(unavailable());
    };
    serde_json::to_value(candidates).map_err(GatewayApplicationError::internal_from)
}

/// Replaces the names in an epic write's `branches` and `commits` with links
/// the store takes. A name the epic already has is kept without asking Git.
pub(in crate::gateway::application) async fn resolve(
    app: &AppApplication,
    project: &str,
    epic: Option<&str>,
    input: &mut Value,
) -> Result<(), GatewayApplicationError> {
    resolve_by(app, project, epic, input, Instant::now() + GIT_TIMEOUT).await
}

/// The changes of a proposed batch that link branches or commits.
pub(in crate::gateway::application) async fn resolve_proposed(
    app: &AppApplication,
    project: Option<&str>,
    changes: &mut [Value],
) -> Result<(), GatewayApplicationError> {
    let creating = changes.iter().any(|c| c["op"] == "project.create");
    let deadline = Instant::now() + GIT_TIMEOUT;
    for change in changes.iter_mut().filter(|c| c["op"] == "epic.create") {
        drop_empty(change);
    }
    for change in changes
        .iter_mut()
        .filter(|c| KINDS.iter().any(|(key, _)| c.get(key).is_some()))
    {
        let Some(project) = project.filter(|_| !creating) else {
            return Err(public(
                400,
                "git_link_needs_project",
                "Create the project first, then link branches or commits.",
            ));
        };
        let online = app
            .dependencies
            .canon
            .online(AppCanonResource::Canon, project.to_owned())
            .await?;
        if online {
            return Err(public(
                400,
                "canon_online_unsupported",
                "This Canon feature is not available for online projects yet.",
            ));
        }
        let epic = change["id"].as_str().map(str::to_owned);
        resolve_by(app, project, epic.as_deref(), change, deadline).await?;
    }
    Ok(())
}

/// On a new epic an empty list links nothing, the same as leaving it out.
pub(super) fn drop_empty(input: &mut Value) {
    if let Some(fields) = input.as_object_mut() {
        for (key, _) in KINDS {
            if fields
                .get(key)
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty)
            {
                fields.remove(key);
            }
        }
    }
}

async fn resolve_by(
    app: &AppApplication,
    project: &str,
    epic: Option<&str>,
    input: &mut Value,
    deadline: Instant,
) -> Result<(), GatewayApplicationError> {
    let mut asked = Vec::new();
    for (key, kind) in KINDS {
        if let Some(value) = input.get(key) {
            asked.push((key, kind, names(value)?));
        }
    }
    if asked.is_empty() {
        return Ok(());
    }
    let existing = match epic {
        Some(epic) => {
            app.dependencies
                .canon
                .epic_git_links(epic.to_owned())
                .await?
        }
        None => Vec::new(),
    };
    let (mut kept, mut branches, mut commits) = (Vec::new(), Vec::new(), Vec::new());
    for (key, kind, names) in asked {
        let mut list = Vec::new();
        for name in names {
            if existing
                .iter()
                .any(|link| link.kind == kind && link.name == name)
            {
                list.push(json!({"ref":name}));
            } else if kind == Kind::Branch {
                branches.push(name);
            } else {
                commits.push(name);
            }
        }
        kept.push((key, kind, list));
    }
    let found = if branches.is_empty() && commits.is_empty() {
        ResolvedGitLinks::default()
    } else {
        look_up(app, project, branches, commits, deadline).await?
    };
    for (key, kind, mut list) in kept {
        let new = match kind {
            Kind::Branch => &found.branches,
            Kind::Commit => &found.commits,
        };
        for link in new {
            list.push(serde_json::to_value(link).map_err(GatewayApplicationError::internal_from)?);
        }
        // Two spellings of one commit are one link.
        if kind == Kind::Commit {
            let mut seen = std::collections::HashSet::new();
            list.retain(|link| seen.insert(link["ref"].to_string()));
        }
        input[key] = Value::Array(list);
    }
    Ok(())
}

fn names(value: &Value) -> Result<Vec<String>, GatewayApplicationError> {
    value
        .as_array()
        .filter(|list| list.len() <= LIMIT)
        .and_then(|list| {
            list.iter()
                .map(|item| item.as_str().filter(|s| !s.is_empty()).map(str::to_owned))
                .collect()
        })
        .ok_or_else(|| {
            public(
                400,
                "invalid_git_link",
                "Send at most 20 branch names or commit hashes.",
            )
        })
}

async fn look_up(
    app: &AppApplication,
    project: &str,
    branches: Vec<String>,
    commits: Vec<String>,
    deadline: Instant,
) -> Result<ResolvedGitLinks, GatewayApplicationError> {
    let workspace = workspace(app, project).await?;
    let cancel = CancellationToken::new();
    let _cancel = cancel.clone().drop_guard();
    let answered = tokio::time::timeout_at(deadline, async {
        let _turn = app
            .canon_projection_locks
            .acquire(format!("git:{project}"))
            .await;
        app.dependencies
            .session_workspaces
            .git_link_resolve(workspace, branches, commits, cancel)
            .await
    })
    .await;
    let Ok(Ok(Some(found))) = answered else {
        return Err(unavailable());
    };
    if let Some(name) = &found.unknown {
        return Err(public(
            400,
            "git_ref_not_found",
            &format!("\"{name}\" is not in the project's repository."),
        ));
    }
    Ok(found)
}

/// The folder of an active project.
async fn workspace(app: &AppApplication, project: &str) -> Result<String, GatewayApplicationError> {
    let project = project.to_owned();
    app.storage
        .read(move |db| {
            db.query_row(
                "SELECT workspace_path FROM projects WHERE id=?1 AND archived=0",
                params![project],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(AppStorageError::sqlite)
        })
        .await
        .map_err(app_error)?
        .ok_or_else(|| public(404, "project_not_found", "Project not found."))
}

fn unavailable() -> GatewayApplicationError {
    public(
        503,
        "git_unavailable",
        "Git could not read the project's repository.",
    )
}

fn public(status: u16, code: &str, message: &str) -> GatewayApplicationError {
    GatewayApplicationError::Public {
        status,
        code: code.into(),
        message: message.into(),
        source: None,
    }
}
