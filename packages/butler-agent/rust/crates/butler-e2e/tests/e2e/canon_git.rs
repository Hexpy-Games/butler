//! Epics linked to the local branches and commits of their project folder.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use butler_e2e::e2e::git::{git, init_repository, project};
use butler_e2e::e2e::scenario::{Scenario, Setup};
use butler_e2e::e2e::{HarnessError, harness_error};
use serde_json::{Value, json};

mod runs;

/// The id `name` points to.
pub(crate) fn rev(folder: &Path, name: &str) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(["rev-parse", "--verify", name])
        .output()
        .expect("git runs");
    assert!(output.status.success(), "no {name}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// A branch of `main` with one commit of its own; `main` stays checked out.
pub(crate) fn branch_with_commit(folder: &Path, name: &str) {
    git(folder, &["checkout", "-q", "-b", name, "main"]);
    let message = format!("{name} work");
    git(folder, &["commit", "-q", "--allow-empty", "-m", &message]);
    git(folder, &["checkout", "-q", "main"]);
}

pub(crate) fn merge(folder: &Path, name: &str) {
    let message = format!("merge {name}");
    git(folder, &["merge", "-q", "--no-ff", "-m", &message, name]);
}

pub(crate) async fn create(
    s: &Scenario,
    project: &str,
    body: Value,
) -> Result<Value, HarnessError> {
    let reply =
        s.gw.post(&format!("/projects/{project}/canon/epics"), body)
            .await?;
    assert_eq!(reply.status, 201, "{}", reply.text);
    Ok(reply.data().clone())
}

pub(crate) async fn epic(s: &Scenario, id: &str) -> Result<Value, HarnessError> {
    let reply = s.gw.get(&format!("/canon/epics/{id}")).await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    Ok(reply.data().clone())
}

/// `PATCH` with the current revision; the status and body.
pub(crate) async fn edit(
    s: &Scenario,
    id: &str,
    mut body: Value,
) -> Result<(u16, Value), HarnessError> {
    body["expected_revision"] = epic(s, id).await?["revision"].clone();
    let reply = s.gw.patch(&format!("/canon/epics/{id}"), body).await?;
    let value = if reply.status == 200 {
        reply.data().clone()
    } else {
        reply.body.clone()
    };
    Ok((reply.status, value))
}

/// The epic's card on the project's board.
pub(crate) async fn card(s: &Scenario, project: &str, id: &str) -> Result<Value, HarnessError> {
    let reply = s.gw.get(&format!("/projects/{project}/canon")).await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    reply.data()["backlog"]
        .as_array()
        .unwrap()
        .iter()
        .find(|card| card["id"] == id)
        .cloned()
        .ok_or_else(|| harness_error(format!("no card {id}: {}", reply.text)))
}

async fn git_links(s: &Scenario, project: &str) -> Result<Vec<Value>, HarnessError> {
    let reply = s.gw.get(&format!("/projects/{project}/canon/git")).await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    Ok(reply.data()["links"].as_array().unwrap().clone())
}

/// ref => state of the project's links.
async fn states(s: &Scenario, project: &str) -> Result<BTreeMap<String, String>, HarnessError> {
    Ok(git_links(s, project)
        .await?
        .iter()
        .map(|link| {
            let text = |key: &str| link[key].as_str().unwrap().to_owned();
            (text("ref"), text("state"))
        })
        .collect())
}

fn expected(states: &[(&str, &str)]) -> BTreeMap<String, String> {
    states
        .iter()
        .map(|(name, state)| ((*name).to_owned(), (*state).to_owned()))
        .collect()
}

/// Nothing Butler saw of a link is in an answer.
fn names_only(value: &Value) {
    match value {
        Value::Object(fields) => {
            for (key, value) in fields {
                assert!(
                    !["tip", "pushed_tip", "linked_tip", "linked_by", "worked"]
                        .contains(&key.as_str()),
                    "forbidden key: {key}"
                );
                names_only(value);
            }
        }
        Value::Array(items) => items.iter().for_each(names_only),
        _ => {}
    }
}

pub(crate) fn link(kind: &str, name: &str) -> Value {
    json!({"kind": kind, "repo": "", "ref": name})
}

#[tokio::test]
async fn gl_01_link_conflict_and_unlink() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("GL-01")?.start().await?;
    let (project_id, repo) = project(&s, "Linked Repo").await?;
    init_repository(&repo)?;
    branch_with_commit(&repo, "topic-one");
    let commit = rev(&repo, "topic-one");
    let id = create(&s, &project_id, json!({"title": "Linked"})).await?["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let before = epic(&s, &id).await?["revision"].clone();
    let body = json!({"branches": ["topic-one"], "commits": [&commit[..10]]});
    let (status, linked) = edit(&s, &id, body).await?;
    assert_eq!(status, 200, "{linked}");
    let links = json!([link("branch", "topic-one"), link("commit", &commit)]);
    assert_eq!(linked["git"], links);
    names_only(&linked);
    let on_board = card(&s, &project_id, &id).await?;
    assert_eq!(on_board["git"], links);
    names_only(&on_board);

    let stale =
        s.gw.patch(
            &format!("/canon/epics/{id}"),
            json!({"expected_revision": before, "branches": []}),
        )
        .await?;
    assert_eq!(stale.status, 409, "{}", stale.text);
    assert_eq!(stale.error_code(), Some("conflict"));
    let (status, refused) = edit(&s, &id, json!({"branches": ["no-such-branch"]})).await?;
    assert_eq!(status, 400, "{refused}");
    assert_eq!(refused["error"]["code"], "git_ref_not_found");
    let many: Vec<String> = (0..21).map(|n| format!("branch-{n}")).collect();
    let (status, refused) = edit(&s, &id, json!({"branches": many})).await?;
    assert_eq!(status, 400, "{refused}");
    assert_eq!(epic(&s, &id).await?["git"], links);

    let (status, unlinked) = edit(&s, &id, json!({"branches": [], "commits": []})).await?;
    assert_eq!(status, 200, "{unlinked}");
    assert!(unlinked.get("git").is_none(), "{unlinked}");
    let activity = unlinked["activity"].as_array().unwrap();
    assert!(
        activity.iter().any(|item| item["kind"] == "edited"),
        "{activity:?}"
    );
    assert!(!unlinked["activity"].to_string().contains("topic-one"));
    s.finish().await
}

/// The repository of GL-02: `main` pushed to a bare origin, and branches
/// off its first commit.
fn states_repository(s: &Scenario, repo: &Path) -> Result<(), HarnessError> {
    init_repository(repo)?;
    let remote = s.sandbox.root.join("remote.git");
    let remote = remote.to_str().unwrap();
    git(&s.sandbox.root, &["init", "-q", "--bare", remote]);
    git(repo, &["remote", "add", "origin", remote]);
    git(repo, &["push", "-q", "-u", "origin", "main"]);
    for name in ["feature", "ff", "remote-only", "remote-merged", "side"] {
        branch_with_commit(repo, name);
    }
    git(repo, &["branch", "empty", "main"]);
    git(repo, &["branch", "never", "main"]);
    git(
        repo,
        &["push", "-q", "origin", "remote-only", "remote-merged"],
    );
    git(repo, &["branch", "-q", "-D", "remote-only"]);
    Ok(())
}

#[tokio::test]
async fn gl_02_states_follow_the_local_repository() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("GL-02")?.start().await?;
    let (project_id, repo) = project(&s, "State Repo").await?;
    states_repository(&s, &repo)?;
    let (main, side) = (rev(&repo, "main"), rev(&repo, "side"));
    let branches = [
        "feature",
        "ff",
        "empty",
        "never",
        "remote-only",
        "remote-merged",
    ];
    let body = json!({"title": "States", "branches": branches, "commits": [main, side]});
    create(&s, &project_id, body).await?;
    let mut now = expected(&[
        ("feature", "working"),
        ("ff", "working"),
        ("empty", "working"),
        ("never", "working"),
        ("remote-only", "working"),
        ("remote-merged", "working"),
        (&side, "working"),
        (&main, "merged"),
    ]);
    assert_eq!(states(&s, &project_id).await?, now);

    git(&repo, &["merge", "-q", "--ff-only", "ff"]);
    git(&repo, &["branch", "-q", "-f", "empty", "main"]);
    git(&repo, &["branch", "-q", "-D", "never"]);
    merge(&repo, "feature");
    // Merged on the origin only: the local main stays behind.
    git(&repo, &["checkout", "-q", "-b", "release", "main"]);
    merge(&repo, "remote-merged");
    git(&repo, &["push", "-q", "origin", "release:main"]);
    git(&repo, &["checkout", "-q", "main"]);
    git(&repo, &["branch", "-q", "-D", "release"]);
    for (name, state) in [
        ("feature", "merged"),
        ("ff", "merged"),
        ("never", "missing"),
        ("remote-merged", "merged"),
    ] {
        now.insert(name.to_owned(), state.to_owned());
    }
    assert_eq!(states(&s, &project_id).await?, now);

    git(&repo, &["branch", "-q", "-D", "feature"]);
    assert_eq!(states(&s, &project_id).await?, now);
    s.finish().await
}

#[tokio::test]
async fn gl_03_missing_links_survive_edits() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("GL-03")?.start().await?;
    let (project_id, repo) = project(&s, "Missing Repo").await?;
    init_repository(&repo)?;
    branch_with_commit(&repo, "gone");
    branch_with_commit(&repo, "kept");
    let body = json!({"title": "Keep", "branches": ["gone"]});
    let id = create(&s, &project_id, body).await?["id"]
        .as_str()
        .unwrap()
        .to_owned();
    git(&repo, &["branch", "-q", "-D", "gone"]);
    assert_eq!(
        states(&s, &project_id).await?,
        expected(&[("gone", "missing")])
    );
    let (status, renamed) = edit(&s, &id, json!({"title": "Renamed"})).await?;
    assert_eq!(status, 200, "{renamed}");
    assert_eq!(renamed["git"], json!([link("branch", "gone")]));
    let (status, both) = edit(&s, &id, json!({"branches": ["kept", "gone"]})).await?;
    assert_eq!(status, 200, "{both}");
    assert_eq!(
        states(&s, &project_id).await?,
        expected(&[("gone", "missing"), ("kept", "working")])
    );
    let (status, removed) = edit(&s, &id, json!({"branches": ["kept"]})).await?;
    assert_eq!(status, 200, "{removed}");
    assert_eq!(removed["git"], json!([link("branch", "kept")]));

    // Without a known default branch, a branch is not remembered as worked on.
    let (trunk_id, trunk) = project(&s, "Trunk Repo").await?;
    init_repository(&trunk)?;
    git(&trunk, &["branch", "-m", "main", "trunk"]);
    git(&trunk, &["branch", "plain", "trunk"]);
    let body = json!({"title": "Plain", "branches": ["plain"]});
    create(&s, &trunk_id, body).await?;
    let working = expected(&[("plain", "working")]);
    assert_eq!(states(&s, &trunk_id).await?, working);
    git(&trunk, &["branch", "-m", "trunk", "main"]);
    assert_eq!(states(&s, &trunk_id).await?, working);
    s.finish().await
}

/// A commit made at `date`, which orders branches by recency.
fn commit_at(repo: &Path, message: &str, date: &str) {
    let status = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["-c", "user.name=Butler E2E"])
        .args(["-c", "user.email=e2e@example.invalid"])
        .args(["-c", "commit.gpgsign=false"])
        .args(["commit", "-q", "--allow-empty", "-m", message])
        .env("GIT_COMMITTER_DATE", date)
        .status()
        .expect("git runs");
    assert!(status.success(), "commit {message}");
}

#[tokio::test]
async fn gl_10_candidates() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("GL-10")?.start().await?;
    let (project_id, repo) = project(&s, "Candidate Repo").await?;
    init_repository(&repo)?;
    let remote = s.sandbox.root.join("remote.git");
    let remote = remote.to_str().unwrap();
    git(&s.sandbox.root, &["init", "-q", "--bare", remote]);
    git(&repo, &["remote", "add", "origin", remote]);
    git(&repo, &["push", "-q", "-u", "origin", "main"]);
    // The tied branches are made last name first.
    let tied = ["tie-f", "tie-e", "tie-d", "tie-c", "tie-b", "tie-a"];
    let dated = [("older", 2031), ("newer", 2032), ("shared", 2033)];
    for (name, year) in dated.into_iter().chain(tied.map(|name| (name, 2030))) {
        git(&repo, &["checkout", "-q", "-b", name, "main"]);
        commit_at(
            &repo,
            &format!("{name} work"),
            &format!("{year}-01-01T00:00:00Z"),
        );
        git(&repo, &["checkout", "-q", "main"]);
    }
    git(&repo, &["push", "-q", "origin", "newer", "shared"]);
    git(&repo, &["branch", "-q", "-D", "shared"]);
    let reply =
        s.gw.get(&format!("/projects/{project_id}/canon/git/candidates"))
            .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    assert_eq!(
        reply.data()["branches"],
        json!([
            "shared", "newer", "older", "tie-a", "tie-b", "tie-c", "tie-d", "tie-e", "tie-f"
        ])
    );
    let commits = reply.data()["commits"].as_array().unwrap();
    let titles: Vec<&Value> = commits.iter().map(|commit| &commit["title"]).collect();
    assert_eq!(
        titles,
        [
            "shared work",
            "newer work",
            "older work",
            "tie-a work",
            "tie-b work",
            "tie-c work",
            "tie-d work",
            "tie-e work",
            "tie-f work",
            "first"
        ]
    );
    assert_eq!(commits[9]["ref"], rev(&repo, "main"));
    s.finish().await
}

#[tokio::test]
async fn gl_19_a_branch_of_a_missing_object_breaks_nothing() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("GL-19")?.start().await?;
    let (project_id, repo) = project(&s, "Broken Ref Repo").await?;
    init_repository(&repo)?;
    branch_with_commit(&repo, "healthy");
    branch_with_commit(&repo, "broken");
    let body = json!({"title": "Both", "branches": ["healthy", "broken"]});
    create(&s, &project_id, body).await?;
    let id = format!("{}\n", "1234567890".repeat(4));
    std::fs::write(repo.join(".git/refs/heads/broken"), id)?;
    let candidates =
        s.gw.get(&format!("/projects/{project_id}/canon/git/candidates"))
            .await?;
    assert_eq!(candidates.status, 200, "{}", candidates.text);
    assert_eq!(candidates.data()["branches"], json!(["healthy"]));
    assert_eq!(
        states(&s, &project_id).await?,
        expected(&[("broken", "missing"), ("healthy", "working")])
    );
    s.finish().await
}
