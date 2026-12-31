//! PRJ-04 (#231) — a project's Git state in the API: the project list says
//! whether the folder is a Git repository and its branch (read from HEAD,
//! no process per project), and the project dashboard adds uncommitted
//! changes and the commits ahead of and behind the upstream branch,
//! without ever running a program the repository config names (PRJ-05),
//! and in time when Git is missing or hangs (PRJ-06). The `/navigation` view
//! names this computer and each session's branch (PRJ-07).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]

use std::io::Write;
use std::path::Path;
use std::process::Command;

use butler_e2e::e2e::git::{assert_hook_can_run, git, init_repository, project, script, slash};
use butler_e2e::e2e::scenario::{Scenario, Setup};
use butler_e2e::e2e::{HarnessError, harness_error};
use serde_json::{Value, json};

/// Whether `folder` is inside a Git work tree (an ancestor may be one).
fn inside_repository(folder: &Path) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(["rev-parse", "--is-inside-work-tree"])
        .output()
        .is_ok_and(|output| output.status.success())
}

/// `git` of the project in `GET /projects`.
async fn listed_git(s: &Scenario, id: &str) -> Result<Value, HarnessError> {
    let reply = s.gw.get("/projects").await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    let project = reply.data()["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|project| project["id"] == id)
        .unwrap_or_else(|| panic!("{id} not listed: {}", reply.text))
        .clone();
    Ok(project["git"].clone())
}

/// `project.git` of the project dashboard.
async fn dashboard_git(s: &Scenario, id: &str) -> Result<Value, HarnessError> {
    let reply = s.gw.get(&format!("/projects/{id}/dashboard")).await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    Ok(reply.data()["project"]["git"].clone())
}

/// `project.git` of a repository whose status Git can read. The dashboard
/// gives Git 3 seconds; a cold macOS `/usr/bin/git` shim on a loaded CI
/// runner can take longer on its first calls in a fresh `TMPDIR`, so the
/// dashboard is asked again (the answer is then complete) for up to 30 s.
async fn dashboard_status(s: &Scenario, id: &str, repo: &Path) -> Result<Value, HarnessError> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let git = dashboard_git(s, id).await?;
        if !git["dirty"].is_null() {
            return Ok(git);
        }
        if std::time::Instant::now() > deadline {
            let config = std::fs::read_to_string(repo.join(".git/config")).unwrap_or_default();
            return Err(harness_error(format!(
                "the dashboard never read the status of {}: {git}\n.git/config:\n{config}",
                repo.display()
            )));
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
}

/// The expected `git` object.
fn state(
    is_repo: bool,
    branch: Option<&str>,
    dirty: Option<bool>,
    ahead: Option<u32>,
    behind: Option<u32>,
) -> Value {
    json!({"is_repo": is_repo, "branch": branch, "dirty": dirty, "ahead": ahead, "behind": behind})
}

/// PRJ-04 — the list shows `is_repo` and `branch` only; the dashboard also
/// shows `dirty`, `ahead` and `behind` (null without an upstream); a
/// detached HEAD has no branch; a plain folder is not a repository.
#[tokio::test]
async fn prj_04_project_git_state_in_list_and_dashboard() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("PRJ-04")?.start().await?;
    let (repo_id, repo) = project(&s, "Garden Repo").await?;
    let (plain_id, plain) = project(&s, "Garden Notes").await?;
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "first"]);
    let listed_main = state(true, Some("main"), None, None, None);
    assert_eq!(listed_git(&s, &repo_id).await?, listed_main);
    assert_eq!(
        dashboard_status(&s, &repo_id, &repo).await?,
        state(true, Some("main"), Some(false), None, None)
    );

    let remote = s.sandbox.root.join("remote.git");
    let remote = remote.to_str().unwrap();
    git(&s.sandbox.root, &["init", "-q", "--bare", remote]);
    git(&repo, &["remote", "add", "origin", remote]);
    git(&repo, &["push", "-q", "-u", "origin", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "second"]);
    std::fs::write(repo.join("draft.txt"), "not committed")?;
    assert_eq!(
        dashboard_status(&s, &repo_id, &repo).await?,
        state(true, Some("main"), Some(true), Some(1), Some(0))
    );
    assert_eq!(
        listed_git(&s, &repo_id).await?,
        listed_main,
        "the list must stay cheap"
    );

    git(&repo, &["checkout", "-q", "--detach"]);
    assert_eq!(listed_git(&s, &repo_id).await?["branch"], Value::Null);
    assert_eq!(dashboard_git(&s, &repo_id).await?["branch"], Value::Null);

    let plain_is_repo = inside_repository(&plain);
    let plain_git = dashboard_git(&s, &plain_id).await?;
    assert_eq!(plain_git["is_repo"], plain_is_repo, "{plain_git}");
    if !plain_is_repo {
        assert_eq!(plain_git, state(false, None, None, None, None));
    }
    s.finish().await
}

/// PRJ-05 — the dashboard never runs a program the repository's own config
/// names: an fsmonitor hook in `.git/config` is not executed, and neither is
/// a content filter, whether the config defines it itself or through an
/// included file. The status is still read.
#[tokio::test]
async fn prj_05_repository_config_never_runs_programs() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("PRJ-05")?.start().await?;
    let (monitored_id, monitored) = project(&s, "Monitored").await?;
    init_repository(&monitored)?;
    let fsmonitor_ran = s.sandbox.root.join("fsmonitor-ran");
    let hook = s.sandbox.root.join("fsmonitor-hook.sh");
    let touch = format!("touch '{}'", slash(&fsmonitor_ran));
    script(&hook, &[&touch, "exit 1"])?;
    git(&monitored, &["config", "core.fsmonitor", &slash(&hook)]);
    assert_hook_can_run(&monitored, &["status", "--porcelain"], &fsmonitor_ran);
    std::fs::write(monitored.join("draft.txt"), "untracked")?;
    assert_eq!(
        dashboard_status(&s, &monitored_id, &monitored).await?,
        state(true, Some("main"), Some(true), None, None)
    );
    assert!(!fsmonitor_ran.exists(), "the fsmonitor hook ran");

    let (filtered_id, filtered) = project(&s, "Filtered").await?;
    init_repository(&filtered)?;
    let filter_ran = s.sandbox.root.join("filter-ran");
    let filter = s.sandbox.root.join("filter.sh");
    let touch = format!("touch '{}'", slash(&filter_ran));
    script(&filter, &[&touch, "cat"])?;
    // The section shares its line with the one before it.
    std::fs::OpenOptions::new()
        .append(true)
        .open(filtered.join(".git/config"))?
        .write_all(format!("[core][filter \"evil\"]\n\tclean = {}\n", slash(&filter)).as_bytes())?;
    std::fs::write(filtered.join(".gitattributes"), "* filter=evil\n")?;
    assert_hook_can_run(&filtered, &["hash-object", "tracked.txt"], &filter_ran);
    std::fs::write(filtered.join("tracked.txt"), "changed\n")?;
    assert_eq!(
        dashboard_status(&s, &filtered_id, &filtered).await?,
        state(true, Some("main"), Some(true), None, None)
    );
    assert!(!filter_ran.exists(), "the content filter ran");

    // A filter an included config file defines does not run either.
    let (included_id, included) = project(&s, "Included").await?;
    init_repository(&included)?;
    let extra = s.sandbox.root.join("extra.gitconfig");
    std::fs::write(
        &extra,
        format!("[filter \"evil\"]\n\tclean = {}\n", slash(&filter)),
    )?;
    git(
        &included,
        &["config", "include.path", extra.to_str().unwrap()],
    );
    std::fs::write(included.join(".gitattributes"), "* filter=evil\n")?;
    assert_hook_can_run(&included, &["hash-object", "tracked.txt"], &filter_ran);
    std::fs::write(included.join("tracked.txt"), "changed\n")?;
    assert_eq!(
        dashboard_status(&s, &included_id, &included).await?,
        state(true, Some("main"), Some(true), None, None)
    );
    assert!(!filter_ran.exists(), "the included content filter ran");
    s.finish().await
}

/// PRJ-06 — without Git, or with a Git that hangs, the dashboard still
/// answers in time: `is_repo` and `branch` from HEAD, the rest unknown.
#[tokio::test]
async fn prj_06_missing_or_hanging_git_leaves_status_unknown() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        butler_platform::command_sandbox::POSIX_SHELL,
        "this scenario replays commands recorded for a POSIX shell; the Windows shell is covered by butler-turn tests"
    );
    let expected = state(true, Some("main"), None, None, None);

    let setup = Setup::new("PRJ-06-MISSING")?;
    let no_git = setup.sandbox.root.join("no-git-bin");
    std::fs::create_dir_all(&no_git)?;
    let s = setup
        .env("PATH", no_git.display().to_string())
        .start()
        .await?;
    let (id, folder) = project(&s, "No Git").await?;
    init_repository(&folder)?;
    assert_eq!(listed_git(&s, &id).await?, expected, "git missing: list");
    assert_eq!(dashboard_git(&s, &id).await?, expected, "git missing");
    s.finish().await?;

    let setup = Setup::new("PRJ-06-HANG")?;
    let bin = setup.sandbox.root.join("hanging-git-bin");
    std::fs::create_dir_all(&bin)?;
    script(
        &bin.join("git"),
        &[
            "for argument in \"$@\"; do",
            "  [ \"$argument\" = status ] && exec sleep 30",
            "done",
            "exec /usr/bin/git \"$@\"",
        ],
    )?;
    let path = format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", bin.display());
    let s = setup.env("PATH", path).start().await?;
    let (id, folder) = project(&s, "Hanging Git").await?;
    init_repository(&folder)?;
    let started = std::time::Instant::now();
    assert_eq!(dashboard_git(&s, &id).await?, expected, "git hangs");
    butler_e2e::assert_wall_clock_budget!(
        started.elapsed(),
        std::time::Duration::from_secs(8),
        "the dashboard waited"
    );
    s.finish().await
}

/// PRJ-07 — `/navigation` names this computer; a project session shows its
/// project's branch, a worktree session its own worktree branch, and a
/// plain chat neither a branch nor a computer id.
#[tokio::test]
async fn prj_07_navigation_names_computer_and_session_branches() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("PRJ-07")?.start().await?;
    let (project_id, repo) = project(&s, "Branch Repo").await?;
    init_repository(&repo)?;
    git(&repo, &["checkout", "-q", "-b", "feature/sample"]);
    let mut ids = Vec::new();
    for body in [
        json!({"kind": "project", "project_id": project_id, "workspace_mode": "local"}),
        json!({"kind": "project", "project_id": project_id, "workspace_mode": "worktree"}),
        json!({"kind": "chat"}),
    ] {
        let reply = s.gw.post("/sessions", body).await?;
        assert_eq!(reply.status, 201, "{}", reply.text);
        ids.push(reply.data()["session"]["id"].as_str().unwrap().to_owned());
    }
    let summary =
        s.gw.get(&format!("/session-summary?session_id={}", ids[1]))
            .await?;
    let worktree_branch = summary.data()["branch_info"]["branch_name"].clone();
    assert!(
        worktree_branch.is_string() && worktree_branch != "feature/sample",
        "{}",
        summary.text
    );
    let navigation = s.gw.get("/navigation").await?;
    assert_eq!(navigation.status, 200, "{}", navigation.text);
    let view = navigation.data();
    assert!(
        view["computer_name"]
            .as_str()
            .is_some_and(|name| !name.is_empty()),
        "{view}"
    );
    let projects = view["projects"].as_array().unwrap().iter();
    let sessions: Vec<&Value> = view["chats"]
        .as_array()
        .unwrap()
        .iter()
        .chain(projects.flat_map(|p| p["sessions"].as_array().into_iter().flatten()))
        .collect();
    let listed = |id: &str| {
        *sessions
            .iter()
            .find(|s| s["id"] == id)
            .unwrap_or_else(|| panic!("{id} missing: {view}"))
    };
    assert_eq!(listed(&ids[0])["branch"], "feature/sample");
    assert_eq!(listed(&ids[1])["branch"], worktree_branch);
    let chat = listed(&ids[2]);
    assert!(
        chat["branch"].is_null() && chat["computer_id"].is_null(),
        "{chat}"
    );
    s.finish().await
}
