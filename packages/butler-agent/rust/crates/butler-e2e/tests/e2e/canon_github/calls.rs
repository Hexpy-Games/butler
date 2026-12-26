//! When `gh` runs, and what it is given.
use super::*;
use butler_platform::secure_fs::Canonical as _;
use std::time::{Duration, Instant};

async fn candidates(s: &Scenario, project: &str, query: &str) -> Result<Value, HarnessError> {
    let path = format!("/projects/{project}/canon/git/candidates{query}");
    let reply = s.gw.get(&path).await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    Ok(reply.data().clone())
}

#[tokio::test]
async fn gh_13_the_setting_off_runs_nothing() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (setup, fake) = setup("GL-13")?;
    let s = setup.start().await?;
    let (project_id, repo) = hosted(&s, "Switched Off", SHOP).await?;
    branch_with_commit(&repo, "topic");
    publish(&repo, "topic");
    let tip = rev(&repo, "topic");
    let mut draft = pull(2, "Second", "other", &tip);
    draft["isDraft"] = true.into();
    draft["updatedAt"] = "2026-02-01T00:00:00Z".into();
    let pulls = json!([pull(1, "First", "topic", &tip), draft]);
    let world = json!({"acme/shop": repository(json!({"topic": tip}), pulls)});
    fake.serve("ok", &world)?;
    let body = json!({"title": "Off", "branches": ["topic"]});
    let epic_data = create(&s, &project_id, body).await?;
    let id = epic_data["id"].as_str().unwrap();

    card(&s, &project_id, id).await?;
    epic(&s, id).await?;
    let local = answer(&s, &project_id, false).await?;
    assert_eq!(answer(&s, &project_id, true).await?, local);
    assert_eq!(states_of(&local), expected(&[("topic", "working")]));
    assert_eq!(local["hosting"], hosting(false, false, None));
    candidates(&s, &project_id, "").await?;
    let none = json!({"pulls": [], "problem": null});
    assert_eq!(candidates(&s, &project_id, "?remote=1").await?, none);
    assert_eq!(
        fake.runs(),
        Vec::<Value>::new(),
        "gh ran with the setting off"
    );

    enable(&s, true).await?;
    let repo_name = "github.com/acme/shop";
    let open = json!({"pulls": [
        {"repo": repo_name, "ref": "2", "title": "Second"},
        {"repo": repo_name, "ref": "1", "title": "First"},
    ], "problem": null});
    assert_eq!(candidates(&s, &project_id, "?remote=1").await?, open);
    let (status, linked) = edit(&s, id, json!({"prs": ["#2"]})).await?;
    assert_eq!(status, 200, "{linked}");
    let asked = answer(&s, &project_id, true).await?;
    assert_eq!(
        states_of(&asked),
        expected(&[("topic", "open"), ("2", "draft")])
    );

    enable(&s, false).await?;
    let before = fake.runs().len();
    let off = answer(&s, &project_id, true).await?;
    assert_eq!(
        states_of(&off),
        expected(&[("topic", "working"), ("2", "unknown")])
    );
    assert_eq!(off["hosting"], hosting(false, false, None));
    enable(&s, true).await?;
    let dropped = answer(&s, &project_id, false).await?;
    assert_eq!(
        states_of(&dropped),
        expected(&[("topic", "working"), ("2", "null")])
    );
    assert_eq!(fake.runs().len(), before, "gh ran without being asked");
    switched_under_way(&s, &fake, &project_id, id).await?;
    s.finish().await
}

/// The local states with nothing asked: `pr` is the pull request's.
fn unasked(pr: &str) -> BTreeMap<String, String> {
    expected(&[("topic", "working"), ("2", pr)])
}

async fn switch_off(s: &Scenario) -> Result<Instant, HarnessError> {
    enable(s, false).await?;
    Ok(Instant::now())
}

/// Work under way ends with the switch, and leaves nothing behind.
async fn switched_under_way(
    s: &Scenario,
    fake: &Fake,
    project: &str,
    id: &str,
) -> Result<(), HarnessError> {
    let asked = answer(s, project, true).await?;
    assert_eq!(asked["hosting"], hosting(true, true, None), "{asked}");
    // Off and on again with no request between.
    enable(s, false).await?;
    enable(s, true).await?;
    let fresh = answer(s, project, false).await?;
    assert_eq!(states_of(&fresh), unasked("null"), "old facts survived");

    // Switched off while the request waits for its turn.
    let before = fake.runs().len();
    let (waiting, switched) = tokio::join!(
        async { (answer(s, project, true).await, Instant::now()) },
        async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            switch_off(s).await
        },
    );
    let (waiting, done) = (waiting.0?, waiting.1);
    assert_eq!(fake.runs().len(), before, "gh ran after the switch");
    assert_eq!(waiting["hosting"], hosting(false, false, None), "{waiting}");
    assert_eq!(states_of(&waiting), unasked("unknown"));
    butler_e2e::assert_wall_clock_budget!(
        done.saturating_duration_since(switched?),
        Duration::from_secs(4),
        "the waiting request outlived the switch"
    );
    hanging_at_switch(s, fake, project, id).await
}

/// Switched off while a refresh and a lookup each have a run under way.
async fn hanging_at_switch(
    s: &Scenario,
    fake: &Fake,
    project: &str,
    id: &str,
) -> Result<(), HarnessError> {
    enable(s, true).await?;
    fake.amend("mode", "hang".into())?;
    let before = fake.runs().len();
    let (refresh, linking, switched) = tokio::join!(
        async { (answer(s, project, true).await, Instant::now()) },
        async {
            fake.started(before + 1).await;
            let reply = edit(s, id, json!({"prs": ["#2", "#1"]})).await;
            (reply, Instant::now())
        },
        async {
            fake.started(before + 2).await;
            switch_off(s).await
        },
    );
    let switched = switched?;
    let ((refresh, refreshed), (linking, linked)) = (refresh, linking);
    let refresh = refresh?;
    assert_eq!(refresh["hosting"], hosting(false, false, None), "{refresh}");
    assert_eq!(states_of(&refresh), unasked("unknown"));
    for done in [refreshed, linked] {
        butler_e2e::assert_wall_clock_budget!(
            done.saturating_duration_since(switched),
            Duration::from_secs(4),
            "a run outlived the switch"
        );
    }
    let (status, reply) = linking?;
    assert_eq!(status, 400, "{reply}");
    assert_eq!(reply["error"]["code"], "git_hosting_off");

    enable(s, true).await?;
    let fresh = answer(s, project, false).await?;
    assert_eq!(states_of(&fresh), unasked("null"), "{fresh}");
    assert_eq!(fresh["hosting"], hosting(true, true, None));
    assert_eq!(fake.runs().len(), before + 2);
    Ok(())
}

/// Every file below `folder`, as text.
fn text_below(folder: &Path, into: &mut String) -> Result<(), HarnessError> {
    for found in std::fs::read_dir(folder)? {
        let path = found?.path();
        if path.is_dir() {
            text_below(&path, into)?;
        } else {
            into.push_str(&String::from_utf8_lossy(&std::fs::read(path)?));
        }
    }
    Ok(())
}

/// Each run is the one command, in the data folder, with the reduced
/// environment, and names nothing outside its variables.
fn check_runs(runs: &[Value], data: &Path) -> Result<(), HarnessError> {
    let command = [
        "api",
        "graphql",
        "--hostname",
        "github.com",
        "--include",
        "--input",
        "-",
    ];
    for run in runs {
        assert_eq!(run["args"], json!(command));
        let cwd = Path::new(run["cwd"].as_str().unwrap()).canonical()?;
        assert_eq!(cwd, data.canonical()?);
        for name in run["env"].as_array().unwrap() {
            let name = name.as_str().unwrap().to_ascii_uppercase();
            let withheld = [
                "GH_HOST",
                "GH_REPO",
                "GH_DEBUG",
                "DEBUG",
                "GH_FORCE_TTY",
                "CLICOLOR_FORCE",
                "CLAUDE_CODE_OAUTH_TOKEN",
            ];
            assert!(
                !withheld.contains(&name.as_str()) && !name.starts_with("BUTLER_"),
                "gh inherited {name}"
            );
        }
        let values = json!({
            "GH_PROMPT_DISABLED": "1",
            "GH_NO_UPDATE_NOTIFIER": "1",
            "GH_TELEMETRY": "false",
        });
        assert_eq!(run["values"], values);
        let request: Value = serde_json::from_str(run["stdin"].as_str().unwrap())?;
        let keys: Vec<&String> = request.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["query", "variables"]);
        let query = request["query"].as_str().unwrap();
        for name in ["acme", "shop", "shipped"] {
            assert!(!query.contains(name), "{name} is in the query text");
        }
    }
    Ok(())
}

/// Puts another `gh` first in the agent's PATH, under an entry relative to the
/// folder the agent starts in; the folder of the `gh` that may run.
fn with_relative_entry(setup: Setup) -> Result<(Setup, PathBuf), HarnessError> {
    let root = setup.sandbox.root.clone();
    let other = root.join("relative-tools");
    Fake::install(&root, &other)?;
    // The harness starts the agent in this process's folder.
    let start = std::env::current_dir()?.canonical()?;
    let mut relative: PathBuf = start.components().skip(1).map(|_| "..").collect();
    relative.extend(other.canonical()?.components().skip(1));
    assert!(relative.is_relative() && start.join(&relative).is_dir());
    let allowed = root.join("gh-bin");
    let host = std::env::var_os("PATH").unwrap_or_default();
    let entries = [relative, allowed.clone()];
    let path = std::env::join_paths(entries.into_iter().chain(std::env::split_paths(&host)))
        .expect("PATH entries join");
    Ok((setup.env("PATH", path.to_string_lossy()), allowed))
}

/// Only an absolute PATH entry runs, and `gh` gets no other kind.
fn check_programs(runs: &[Value], allowed: &Path) -> Result<(), HarnessError> {
    for run in runs {
        let program = Path::new(run["program"].as_str().unwrap()).canonical()?;
        assert_eq!(program.parent(), Some(allowed.canonical()?.as_path()));
        let path = run["path"].as_str().unwrap();
        for entry in std::env::split_paths(path) {
            assert!(
                entry.is_absolute(),
                "gh got the PATH entry {}",
                entry.display()
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn gh_14_gh_gets_one_command_and_only_pushed_names() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut setup, fake) = setup("GL-14")?;
    for name in [
        "GH_HOST",
        "GH_REPO",
        "GH_DEBUG",
        "DEBUG",
        "GH_FORCE_TTY",
        "CLICOLOR_FORCE",
        "CLAUDE_CODE_OAUTH_TOKEN",
    ] {
        setup = setup.env(name, "x");
    }
    let (setup, programs) = with_relative_entry(setup)?;
    let s = setup.start().await?;
    enable(&s, true).await?;
    let (project_id, repo) = hosted(&s, "Quiet Calls", SHOP).await?;
    for name in ["shipped", "secret-local-branch", "scratch"] {
        branch_with_commit(&repo, name);
    }
    publish(&repo, "shipped");
    let pushed = rev(&repo, "shipped");
    let unpushed = [rev(&repo, "secret-local-branch"), rev(&repo, "scratch")];
    let title = "MARKER-TITLE-51c2";
    let pulls = json!([pull(1, title, "shipped", &pushed)]);
    let mut shop = repository(json!({"shipped": pushed}), pulls);
    shop["commits"] = json!([pushed]);
    let world = json!({"acme/shop": shop});
    fake.serve("ok", &world)?;
    let body = json!({
        "title": "Quiet",
        "branches": ["shipped", "secret-local-branch"],
        "commits": [pushed, unpushed[1]],
        "prs": ["#1"],
    });
    create(&s, &project_id, body).await?;
    let now = answer(&s, &project_id, true).await?;
    assert_eq!(entry(&now, "1")["title"], title, "{now}");
    candidates(&s, &project_id, "?remote=1").await?;
    fake.serve("signed_out", &world)?;
    let failed = answer(&s, &project_id, true).await?;
    assert_eq!(failed["hosting"]["problem"], "signed_out", "{failed}");

    let runs = fake.runs();
    check_programs(&runs, &programs)?;
    check_runs(&runs, &s.sandbox.data)?;
    let sent: String = runs
        .iter()
        .map(|run| run["stdin"].as_str().unwrap())
        .collect();
    assert!(sent.contains("shipped"), "the pushed branch was not asked");
    for private in ["secret-local-branch", &unpushed[0], &unpushed[1]] {
        assert!(!sent.contains(private), "{private} was sent");
    }
    let mut logs = s.agent.logs();
    text_below(&s.sandbox.data.join("logs"), &mut logs)?;
    for marker in [title, "fake-gh-stderr-7f3a9c"] {
        assert!(!logs.contains(marker), "{marker} is in a log");
    }
    s.finish().await
}
