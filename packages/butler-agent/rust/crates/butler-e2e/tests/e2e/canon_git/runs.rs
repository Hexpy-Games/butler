//! Git that is missing, slow or counted, and a repository that names programs.
use super::*;
use crate::canon_github::{Fake, answer, enable, states_of};
use butler_e2e::e2e::git::{assert_hook_can_run, script, slash};
use std::time::Duration;

/// An agent whose `git` is a script of `lines` before the real one.
async fn wrapped_git(
    name: &str,
    lines: impl Fn(&Path) -> Vec<String>,
    path_after: &str,
) -> Result<Scenario, HarnessError> {
    let setup = Setup::new(name)?;
    let bin = setup.sandbox.root.join("git-bin");
    std::fs::create_dir_all(&bin)?;
    let mut body = lines(&setup.sandbox.root);
    body.push("exec /usr/bin/git \"$@\"".to_owned());
    let body: Vec<&str> = body.iter().map(String::as_str).collect();
    script(&bin.join("git"), &body)?;
    let path = format!("{}{path_after}", bin.display());
    let world = Fake::folder(&setup.sandbox.root);
    setup
        .env("PATH", path)
        .env("FAKE_GH_DIR", world.to_string_lossy())
        .start()
        .await
}

const SYSTEM_PATH: &str = ":/usr/bin:/bin:/usr/sbin:/sbin";

/// A project with one linked branch `topic`; the project and epic ids.
async fn linked_topic(s: &Scenario) -> Result<(String, String), HarnessError> {
    let (project_id, repo) = project(s, "Git Trouble").await?;
    init_repository(&repo)?;
    branch_with_commit(&repo, "topic");
    branch_with_commit(&repo, "other");
    let body = json!({"title": "Linked", "branches": ["topic"]});
    let id = create(s, &project_id, body).await?["id"]
        .as_str()
        .unwrap()
        .to_owned();
    Ok((project_id, id))
}

#[tokio::test]
async fn gl_04_git_missing_or_hanging() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        butler_platform::command_sandbox::POSIX_SHELL,
        "this scenario wraps Git in a POSIX shell script"
    );
    let s = wrapped_git("GL-04-MISSING", |_| Vec::new(), "").await?;
    let (project_id, id) = linked_topic(&s).await?;
    std::fs::remove_file(s.sandbox.root.join("git-bin/git"))?;
    let links = json!([link("branch", "topic")]);
    assert_eq!(card(&s, &project_id, &id).await?["git"], links);
    assert_eq!(
        states(&s, &project_id).await?,
        expected(&[("topic", "unknown")])
    );
    let (status, refused) = edit(&s, &id, json!({"branches": ["topic", "other"]})).await?;
    assert_eq!(status, 503, "{refused}");
    assert_eq!(refused["error"]["code"], "git_unavailable");
    let (status, unlinked) = edit(&s, &id, json!({"branches": []})).await?;
    assert_eq!(status, 200, "{unlinked}");
    s.finish().await?;

    let hang = |root: &Path| {
        let flag = slash(&root.join("hang"));
        vec![format!("[ -f '{flag}' ] && exec sleep 30")]
    };
    let s = wrapped_git("GL-04-HANG", hang, SYSTEM_PATH).await?;
    let (project_id, id) = linked_topic(&s).await?;
    std::fs::write(s.sandbox.root.join("hang"), "")?;
    let started = std::time::Instant::now();
    assert_eq!(
        states(&s, &project_id).await?,
        expected(&[("topic", "unknown")])
    );
    butler_e2e::assert_wall_clock_budget!(
        started.elapsed(),
        Duration::from_secs(8),
        "the Git states waited"
    );
    assert_eq!(
        card(&s, &project_id, &id).await?["git"],
        json!([link("branch", "topic")])
    );
    s.finish().await
}

#[tokio::test]
async fn gl_04_oversized_git_output_is_refused() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("GL-04-LARGE")?.start().await?;
    let (project_id, _) = linked_topic(&s).await?;
    let repo = s.sandbox.home.join("butler-workspace/Git Trouble");
    let message = s.sandbox.root.join("large-message");
    std::fs::write(&message, "a".repeat(17 * 1024 * 1024))?;
    git(&repo, &["checkout", "-q", "other"]);
    let message = slash(&message);
    let commit = ["commit", "--allow-empty", "-q", "-F", &message];
    git(&repo, &commit);
    git(&repo, &["checkout", "-q", "main"]);
    let candidates =
        s.gw.get(&format!("/projects/{project_id}/canon/git/candidates"))
            .await?;
    assert_eq!(candidates.status, 503, "{}", candidates.text);
    assert_eq!(candidates.body["error"]["code"], "git_unavailable");
    assert_eq!(
        states(&s, &project_id).await?,
        expected(&[("topic", "working")])
    );
    s.finish().await
}

/// Half of 200 branches point at a merged side commit, half at an unmerged one.
fn two_hundred_branches(repo: &Path) -> Result<(), HarnessError> {
    init_repository(repo)?;
    branch_with_commit(repo, "done-work");
    branch_with_commit(repo, "open-work");
    merge(repo, "done-work");
    let (done, open) = (rev(repo, "done-work"), rev(repo, "open-work"));
    let refs: Vec<String> = (0..200)
        .map(|n| {
            let tip = if n % 2 == 0 { &done } else { &open };
            format!("create refs/heads/linked-{n:03} {tip}\n")
        })
        .collect();
    let mut child = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["update-ref", "--stdin"])
        .stdin(std::process::Stdio::piped())
        .spawn()?;
    std::io::Write::write_all(&mut child.stdin.take().unwrap(), refs.concat().as_bytes())?;
    assert!(child.wait()?.success(), "update-ref failed");
    Ok(())
}

#[tokio::test]
async fn gl_05_two_hundred_epics_run_git_at_most_four_times() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        butler_platform::command_sandbox::POSIX_SHELL,
        "this scenario wraps Git in a POSIX shell script"
    );
    let count = |root: &Path| vec![format!("echo run >> '{}'", slash(&root.join("runs")))];
    let s = wrapped_git("GL-05", count, SYSTEM_PATH).await?;
    let log = s.sandbox.root.join("runs");
    let runs = || std::fs::read_to_string(&log).map_or(0, |text| text.lines().count());
    let (project_id, repo) = project(&s, "Many Branches").await?;
    two_hundred_branches(&repo)?;
    let mut now = BTreeMap::new();
    for n in 0..200 {
        let name = format!("linked-{n:03}");
        let body = json!({"title": name, "branches": [name]});
        create(&s, &project_id, body).await?;
        let state = if n % 2 == 0 { "merged" } else { "working" };
        now.insert(name, state.to_owned());
    }
    std::fs::write(&log, "")?;
    assert_eq!(states(&s, &project_id).await?, now);
    assert!(runs() <= 4, "first read ran Git {} times", runs());
    let second = git_links(&s, &project_id).await?;
    std::fs::write(&log, "")?;
    let third = git_links(&s, &project_id).await?;
    assert!(runs() <= 1, "unchanged read ran Git {} times", runs());
    assert_eq!(third, second);

    git(&repo, &["checkout", "-q", "linked-000"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "more"]);
    git(&repo, &["checkout", "-q", "main"]);
    now.insert("linked-000".to_owned(), "working".to_owned());
    assert_eq!(states(&s, &project_id).await?, now);

    let (empty_id, _) = project(&s, "No Links").await?;
    std::fs::write(&log, "")?;
    assert_eq!(git_links(&s, &empty_id).await?, Vec::<Value>::new());
    assert_eq!(runs(), 0, "Git ran for a project without links");
    hosted_runs(&s, &project_id, &repo, now, &log).await?;
    s.finish().await
}

/// The same project with the GitHub setting on: at most seven Git calls for
/// a remote answer, six for a local one, two when nothing changed.
async fn hosted_runs(
    s: &Scenario,
    project_id: &str,
    repo: &Path,
    mut now: BTreeMap<String, String>,
    log: &Path,
) -> Result<(), HarnessError> {
    let fake = Fake::install(&s.sandbox.root, &s.sandbox.root.join("git-bin"))?;
    git(
        repo,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/acme/shop.git",
        ],
    );
    let (mut heads, mut ahead) = (json!({}), json!({}));
    for (name, state) in &now {
        let remote = format!("refs/remotes/origin/{name}");
        git(repo, &["update-ref", &remote, name]);
        heads[name] = rev(repo, name).into();
        ahead[name] = u64::from(state == "working").into();
    }
    let pull = json!({
        "number": 1, "title": "One", "state": "OPEN", "isDraft": false,
        "headRefName": "linked-001", "headRefOid": rev(repo, "linked-001"),
        "baseRefName": "main", "closedAt": null, "updatedAt": "2026-01-01T00:00:00Z",
    });
    let shop = json!({"default": "main", "branches": heads, "ahead": ahead, "pulls": [pull]});
    fake.serve("ok", &json!({"acme/shop": shop}))?;
    now.insert("linked-001".to_owned(), "open".to_owned());
    enable(s, true).await?;
    let runs = || std::fs::read_to_string(log).map_or(0, |text| text.lines().count());
    std::fs::write(log, "")?;
    assert_eq!(states_of(&answer(s, project_id, true).await?), now);
    assert!(runs() <= 7, "a refresh ran Git {} times", runs());
    std::fs::write(log, "")?;
    let second = answer(s, project_id, false).await?;
    assert!(runs() <= 6, "a read ran Git {} times", runs());
    std::fs::write(log, "")?;
    assert_eq!(answer(s, project_id, false).await?, second);
    assert!(runs() <= 2, "unchanged read ran Git {} times", runs());
    assert_eq!(states_of(&second), now);
    Ok(())
}

/// Config that names a program wherever a read of the repository could run one.
fn hostile_config(s: &Scenario, repo: &Path) -> Result<std::path::PathBuf, HarnessError> {
    let root = &s.sandbox.root;
    let markers = root.join("markers");
    let hooks = root.join("hooks");
    std::fs::create_dir_all(&markers)?;
    std::fs::create_dir_all(&hooks)?;
    let program = |path: &Path, name: &str| {
        let touch = format!("touch '{}'", slash(&markers.join(name)));
        script(path, &[&touch, "exit 1"])
    };
    let fsmonitor = root.join("fsmonitor.sh");
    program(&fsmonitor, "fsmonitor")?;
    git(repo, &["config", "core.fsmonitor", &slash(&fsmonitor)]);
    assert_hook_can_run(repo, &["status", "--porcelain"], &markers.join("fsmonitor"));
    for (key, name) in [
        ("core.sshCommand", "ssh"),
        ("core.pager", "pager"),
        ("gpg.program", "gpg"),
        ("filter.evil.clean", "clean"),
        ("filter.evil.smudge", "smudge"),
        ("filter.evil.process", "process"),
    ] {
        let path = root.join(format!("{name}.sh"));
        program(&path, name)?;
        git(repo, &["config", key, &slash(&path)]);
    }
    for name in ["reference-transaction", "post-index-change"] {
        program(&hooks.join(name), name)?;
    }
    std::fs::write(repo.join(".gitattributes"), "* filter=evil\n")?;
    for (key, value) in [
        ("log.showSignature", "true"),
        ("core.repositoryformatversion", "1"),
        ("remote.origin.url", "ssh://git@example.invalid/repo.git"),
        ("remote.origin.promisor", "true"),
        ("remote.origin.partialclonefilter", "blob:none"),
        ("extensions.partialclone", "origin"),
        ("core.hooksPath", &slash(&hooks)),
    ] {
        git(repo, &["config", key, value]);
    }
    Ok(markers)
}

#[tokio::test]
async fn gl_06_repository_config_runs_nothing() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = Setup::new("GL-06")?;
    // An inherited GIT_DIR must not point the reads at another repository.
    let elsewhere = setup.sandbox.root.join("no-such-git-dir");
    // A folder of another owner is readable only through the user's own Git settings.
    let s = setup
        .env("GIT_DIR", elsewhere.display().to_string())
        .env("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1")
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "safe.directory")
        .env("GIT_CONFIG_VALUE_0", "*")
        .start()
        .await?;
    let (project_id, repo) = project(&s, "Hostile Repo").await?;
    init_repository(&repo)?;
    branch_with_commit(&repo, "topic");
    branch_with_commit(&repo, "side");
    let side = rev(&repo, "side");
    let markers = hostile_config(&s, &repo)?;
    let body = json!({"title": "Hostile", "branches": ["topic"], "commits": [side]});
    create(&s, &project_id, body).await?;
    // The linked commit's object goes away, as in a partial clone.
    std::fs::remove_file(repo.join(".git/refs/heads/side"))?;
    let object = repo.join(".git/objects").join(&side[..2]).join(&side[2..]);
    std::fs::remove_file(object)?;
    assert_eq!(
        states(&s, &project_id).await?,
        expected(&[("topic", "working"), (&side, "missing")])
    );
    // A damaged branch file must not hide the others.
    std::fs::write(repo.join(".git/refs/heads/broken"), "garbage\n")?;
    let candidates =
        s.gw.get(&format!("/projects/{project_id}/canon/git/candidates"))
            .await?;
    assert_eq!(candidates.status, 200, "{}", candidates.text);
    let branches = candidates.data()["branches"].as_array().unwrap();
    assert!(branches.contains(&json!("topic")), "{}", candidates.text);
    let ran: Vec<_> = std::fs::read_dir(&markers)?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<Result<_, _>>()?;
    assert!(ran.is_empty(), "programs ran: {ran:?}");
    s.finish().await
}
