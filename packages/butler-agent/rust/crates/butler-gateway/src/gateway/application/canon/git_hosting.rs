//! What GitHub says about linked branches, commits and pull requests, and the
//! check of new pull requests. The `git:{project}` lock covers local Git only;
//! it is never held while the host is asked.
use super::super::*;
use super::git::{GIT_TIMEOUT, public, unavailable, workspace};
use butler_canon::store::{GitLink as Link, GitLinkKind as Kind};
use butler_turn::workspace::{
    GitAnswer, GitFact, GitHosting, GitHostingFailure, GitShown, GitSnapshot, Pull, Repository,
    git_asks, pull_link, pull_number,
};
use serde_json::json;
use std::collections::HashSet;
use std::time::Duration;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// The host's owner and the period it may be asked in.
type On = (GitHosting, CancellationToken);

/// The host's owner, and the running period when the setting is on. The period
/// is taken before the setting is read, so the two belong together.
async fn hosting(
    app: &AppApplication,
) -> Result<(Option<GitHosting>, Option<On>), GatewayApplicationError> {
    let hosting = app.dependencies.session_workspaces.git_hosting();
    let held = hosting.map(|hosting| {
        let period = hosting.period();
        (hosting, period)
    });
    let enabled = app.github_status_enabled().await?;
    let hosting = held.as_ref().map(|(hosting, _)| hosting.clone());
    if let Some((hosting, period)) = held.as_ref().filter(|_| !enabled) {
        hosting.disable_period(period);
    }
    Ok((hosting, held.filter(|_| enabled)))
}

/// A settings write that leaves the setting off was committed: the work under
/// way stops at once.
pub(in crate::gateway::application) fn stop(app: &AppApplication) {
    if let Some(hosting) = app.dependencies.session_workspaces.git_hosting() {
        hosting.disable();
    }
}

fn still_on(on: Option<&On>) -> Option<&On> {
    on.filter(|(_, period)| !period.is_cancelled())
}

fn origin(hosting: &GitHosting, snapshot: Option<&GitSnapshot>) -> Option<Repository> {
    hosting.parse_remote(snapshot?.remote.as_deref()?)
}

/// One reading of the folder under the project's turn; `None`: Git could not
/// answer in time.
async fn snapshot(
    app: &AppApplication,
    project: &str,
    workspace: String,
    deadline: Instant,
) -> Option<GitSnapshot> {
    let cancel = CancellationToken::new();
    let _cancel = cancel.clone().drop_guard();
    let answered = tokio::time::timeout_at(deadline, async {
        let _turn = app
            .canon_projection_locks
            .acquire(format!("git:{project}"))
            .await;
        app.dependencies
            .session_workspaces
            .git_snapshot(workspace, true, cancel)
            .await
    })
    .await;
    answered.ok()?.ok()?
}

/// The local Git work of one states request.
struct Local {
    workspace: String,
    /// What is left of the time Git may take.
    budget: Duration,
    snapshot: Option<GitSnapshot>,
    /// The host was asked since the refs were read.
    stale: bool,
}

pub(in crate::gateway::application) async fn states(
    app: &AppApplication,
    project: String,
    remote: bool,
) -> Result<Value, GatewayApplicationError> {
    let mut local = Local {
        workspace: workspace(app, &project).await?,
        budget: GIT_TIMEOUT,
        snapshot: None,
        stale: false,
    };
    let (_, on) = hosting(app).await?;
    let mut links = app.dependencies.canon.git_links(project.clone()).await?;
    if let Some(on) = on.as_ref().filter(|_| remote) {
        ask(app, &project, on, &links, &mut local).await;
    }
    // Switched off meanwhile: everything is answered as with the setting off.
    let running = still_on(on.as_ref());
    let shown = observe(app, &project, running, &mut links, &mut local).await?;
    let listed = answer(&project, running, &links, shown, local.snapshot.as_ref());
    if running.is_none_or(|(_, period)| !period.is_cancelled()) {
        return Ok(listed);
    }
    let shown = observe(app, &project, None, &mut links, &mut local).await?;
    Ok(answer(
        &project,
        None,
        &links,
        shown,
        local.snapshot.as_ref(),
    ))
}

/// Asks the host about the links that can be asked about.
async fn ask(
    app: &AppApplication,
    project: &str,
    (hosting, period): &On,
    links: &[Link],
    local: &mut Local,
) {
    if links.iter().any(|link| link.kind != Kind::Pr) {
        let started = Instant::now();
        let deadline = started + local.budget;
        local.snapshot = snapshot(app, project, local.workspace.clone(), deadline).await;
        local.budget = local.budget.saturating_sub(started.elapsed());
    }
    let origin = origin(hosting, local.snapshot.as_ref());
    let tips = local.snapshot.as_ref().map(GitSnapshot::origin_tips);
    let asks = git_asks(links, origin.as_ref(), &tips.unwrap_or_default());
    if asks.is_empty() {
        return;
    }
    hosting.refresh(project, &asks, period).await;
    local.stale = true;
}

/// The refs as they are now; `origin`'s URL, once read, is kept.
async fn read_folder(
    app: &AppApplication,
    local: &mut Local,
    with_remote: bool,
    cancel: CancellationToken,
) {
    if local.snapshot.is_some() && !local.stale {
        return;
    }
    let earlier = local.snapshot.take();
    let with_remote = with_remote && earlier.is_none();
    let answer = app
        .dependencies
        .session_workspaces
        .git_snapshot(local.workspace.clone(), with_remote, cancel)
        .await;
    local.stale = false;
    local.snapshot = answer.ok().flatten().map(|mut snapshot| {
        snapshot.remote = snapshot
            .remote
            .or_else(|| earlier.and_then(|earlier| earlier.remote));
        snapshot
    });
}

/// The state of each branch and commit link, in their order, and stores what
/// changed; `None`: Git could not answer, or there is none.
async fn observe(
    app: &AppApplication,
    project: &str,
    on: Option<&On>,
    links: &mut Vec<Link>,
    local: &mut Local,
) -> Result<Option<Vec<(Link, GitShown)>>, GatewayApplicationError> {
    if links.is_empty() {
        return Ok(None);
    }
    let cancel = CancellationToken::new();
    let _cancel = cancel.clone().drop_guard();
    let answered = tokio::time::timeout(local.budget, async {
        let _turn = app
            .canon_projection_locks
            .acquire(format!("git:{project}"))
            .await;
        *links = app.dependencies.canon.git_links(project.to_owned()).await?;
        let asked: Vec<Link> = links
            .iter()
            .filter(|link| link.kind != Kind::Pr)
            .cloned()
            .collect();
        if asked.is_empty() {
            return Ok(None);
        }
        read_folder(app, local, on.is_some(), cancel.clone()).await;
        let Some(snapshot) = local.snapshot.clone() else {
            return Ok(None);
        };
        let facts = on.map(|(held, _)| held.facts(project, origin(held, Some(&snapshot))));
        let answer = app
            .dependencies
            .session_workspaces
            .git_link_states(
                local.workspace.clone(),
                snapshot,
                asked.clone(),
                facts,
                cancel,
            )
            .await;
        let Ok(Some(shown)) = answer else {
            return Ok(None);
        };
        let changed = shown
            .iter()
            .zip(&asked)
            .filter(|((seen, _), stored)| seen != *stored)
            .map(|((seen, _), _)| seen.clone())
            .collect();
        app.dependencies.canon.git_observed(changed).await?;
        Ok::<_, GatewayApplicationError>(Some(shown))
    })
    .await;
    match answered {
        Ok(shown) => shown,
        Err(_) => Ok(None),
    }
}

fn answer(
    project: &str,
    on: Option<&On>,
    links: &[Link],
    shown: Option<Vec<(Link, GitShown)>>,
    snapshot: Option<&GitSnapshot>,
) -> Value {
    let origin = on.and_then(|(held, _)| origin(held, snapshot));
    let facts = on.map(|(held, _)| held.facts(project, origin.clone()));
    let mut problem = on.and_then(|(held, _)| held.problem(project));
    let answered = shown.is_some() || links.iter().all(|link| link.kind == Kind::Pr);
    let mut shown = shown.into_iter().flatten();
    let mut observed = Vec::with_capacity(links.len());
    let mut listed = Vec::with_capacity(links.len());
    for link in links {
        if link.kind == Kind::Pr {
            let (fact, no_access, tried) = facts
                .as_ref()
                .map_or((None, false, false), |facts| facts.pull(link));
            let unasked = on.is_some() && !tried;
            let (state, pull) = pull_link(fact, no_access, unasked, problem);
            listed.push(entry(link, &json!(state), pull.as_ref()));
            observed.push(link.clone());
        } else if let Some((seen, shown)) = shown.next() {
            listed.push(entry(&seen, &json!(shown.state), shown.pull.as_ref()));
            observed.push(seen);
        } else {
            listed.push(entry(link, &json!("unknown"), None));
            observed.push(link.clone());
        }
    }
    let tips = snapshot.map(GitSnapshot::origin_tips).unwrap_or_default();
    let ask = on.is_some() && !git_asks(&observed, origin.as_ref(), &tips).is_empty();
    if let Some((held, period)) = on.filter(|_| answered && !ask) {
        held.clear_problem(project, period);
        problem = None;
    }
    json!({"links":listed,"hosting":{"enabled":on.is_some(),"ask":ask,
        "problem":problem.map(GitHostingFailure::code)}})
}

fn entry(link: &Link, state: &Value, pull: Option<&Pull>) -> Value {
    let title = pull.map(|pull| &pull.title).or(link.title.as_ref());
    let named = pull.map(|pull| {
        json!({"number":pull.number,"repo":pull.repository,
            "base":pull.off_default.then_some(&pull.base)})
    });
    json!({"epic_id":link.epic_id,"kind":link.kind,"repo":link.repo,"ref":link.name,
        "title":title,"state":state,"pull":named})
}

/// The recent open pull requests of the folder's `origin`.
pub(in crate::gateway::application) async fn candidates(
    app: &AppApplication,
    project: String,
) -> Result<Value, GatewayApplicationError> {
    let workspace = workspace(app, &project).await?;
    let (_, on) = hosting(app).await?;
    let none = |problem: Option<&str>| json!({"pulls":[],"problem":problem});
    let Some((hosting, period)) = on else {
        return Ok(none(None));
    };
    let deadline = Instant::now() + GIT_TIMEOUT;
    let taken = snapshot(app, &project, workspace, deadline).await;
    let Some(repository) = origin(&hosting, taken.as_ref()) else {
        return Ok(none(None));
    };
    let answered = hosting.open_pulls(&project, &repository, &period).await;
    if period.is_cancelled() {
        return Ok(none(None));
    }
    Ok(match answered {
        Ok(pulls) => {
            let pulls: Vec<Value> = pulls
                .into_iter()
                .map(|pull| {
                    json!({"repo":pull.repository,"ref":pull.number.to_string(),
                        "title":pull.title})
                })
                .collect();
            json!({"pulls":pulls,"problem":null})
        }
        Err(failure) => none(Some(failure.code())),
    })
}

/// The links of an epic write's `prs`. One the epic already has is kept
/// without asking the host; the new ones are looked up with one read.
pub(super) async fn resolve(
    app: &AppApplication,
    project: &str,
    existing: &[Link],
    names: Vec<String>,
    deadline: Instant,
) -> Result<Vec<Value>, GatewayApplicationError> {
    let (hosting, on) = hosting(app).await?;
    let hosting = hosting.ok_or_else(invalid)?;
    let mut base = None;
    if names.iter().any(|name| name.starts_with('#')) {
        let workspace = workspace(app, project).await?;
        let taken = snapshot(app, project, workspace, deadline).await;
        let taken = taken.ok_or_else(unavailable)?;
        base = origin(&hosting, Some(&taken));
    }
    let (mut list, mut new) = (Vec::new(), Vec::<(Repository, u64)>::new());
    let mut typed = Vec::new();
    let mut seen = HashSet::new();
    for name in names {
        let (repository, number) = match name.strip_prefix('#') {
            Some(number) => {
                let number = pull_number(number).ok_or_else(invalid)?;
                (base.clone().ok_or_else(|| not_found(&name))?, number)
            }
            None => hosting.parse_pull(&name).ok_or_else(invalid)?,
        };
        let key = repository.key();
        if !seen.insert((key.clone(), number)) {
            continue;
        }
        let kept = existing.iter().find(|link| {
            link.kind == Kind::Pr
                && link.name == number.to_string()
                && Repository::from_display(&link.repo).is_some_and(|repo| repo.key() == key)
        });
        match kept {
            Some(link) => list.push(json!({"ref":link.name,"repo":link.repo})),
            None => {
                new.push((repository, number));
                typed.push(name);
            }
        }
    }
    if new.is_empty() {
        return Ok(list);
    }
    let found = match &on {
        Some((hosting, period)) => look_up(hosting, project, period, &new, &typed).await,
        None => Err(switched_off()),
    };
    if on.is_some_and(|(_, period)| period.is_cancelled()) {
        return Err(switched_off());
    }
    add_found(&mut list, existing, found?);
    Ok(list)
}

/// What a repository's spelling and a number share.
fn identity(repository: &str, number: &str) -> (String, String) {
    (repository.to_lowercase(), number.to_owned())
}

/// Adds the looked-up links. The host may spell two names the same way (a
/// renamed repository): each pull request is listed once, and one already on
/// the epic is kept as it is.
fn add_found(list: &mut Vec<Value>, existing: &[Link], found: Vec<Value>) {
    let of = |link: &Value| {
        identity(
            link["repo"].as_str().unwrap_or_default(),
            link["ref"].as_str().unwrap_or_default(),
        )
    };
    let mut seen: HashSet<(String, String)> = list.iter().map(&of).collect();
    for link in found {
        let same = of(&link);
        let kept = existing
            .iter()
            .find(|held| held.kind == Kind::Pr && identity(&held.repo, &held.name) == same);
        if seen.insert(same) {
            list.push(kept.map_or(link, |held| json!({"ref":held.name,"repo":held.repo})));
        }
    }
}

async fn look_up(
    hosting: &GitHosting,
    project: &str,
    period: &CancellationToken,
    new: &[(Repository, u64)],
    typed: &[String],
) -> Result<Vec<Value>, GatewayApplicationError> {
    let answers = hosting
        .lookup(project, new, period)
        .await
        .map_err(|_| unanswered())?;
    answers
        .into_iter()
        .zip(typed)
        .map(|(answer, name)| match answer {
            Some(GitAnswer::Fact(GitFact::Pull(Some(pull)))) => Ok(json!({
                "ref":pull.number.to_string(),"repo":pull.repository,"title":pull.title})),
            Some(GitAnswer::Fact(GitFact::Pull(None)) | GitAnswer::NoAccess) => {
                Err(not_found(name))
            }
            _ => Err(unanswered()),
        })
        .collect()
}

fn switched_off() -> GatewayApplicationError {
    public(
        400,
        "git_hosting_off",
        "Turn on GitHub status to link pull requests.",
    )
}

fn invalid() -> GatewayApplicationError {
    public(
        400,
        "invalid_git_link",
        "Send pull request addresses or #numbers.",
    )
}

fn not_found(name: &str) -> GatewayApplicationError {
    public(
        400,
        "git_ref_not_found",
        &format!("\"{name}\" was not found on GitHub."),
    )
}

fn unanswered() -> GatewayApplicationError {
    public(503, "git_hosting_unavailable", "GitHub could not answer.")
}
