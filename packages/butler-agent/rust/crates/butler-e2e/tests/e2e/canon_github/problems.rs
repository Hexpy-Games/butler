//! GitHub that cannot answer, and repositories the user cannot see.
use super::*;
use butler_e2e::e2e::git::{script, slash};
use std::fmt::Write as _;
use std::io::Write as _;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A PR link `#1` and the branch `topic`, whose open PR is `#2`; `#3` is free.
async fn linked(s: &Scenario) -> Result<(String, String, Value), HarnessError> {
    let (project_id, repo) = hosted(s, "Trouble", SHOP).await?;
    branch_with_commit(&repo, "topic");
    publish(&repo, "topic");
    let tip = rev(&repo, "topic");
    let pulls = json!([
        pull(1, "First", "elsewhere", &tip),
        pull(2, "Second", "topic", &tip),
        pull(3, "Third", "later", &tip),
    ]);
    let world = json!({"acme/shop": repository(json!({"topic": tip}), pulls)});
    let body = json!({"title": "Linked", "branches": ["topic"]});
    let id = create(s, &project_id, body).await?["id"]
        .as_str()
        .unwrap()
        .to_owned();
    Ok((project_id, id, world))
}

async fn link_first(s: &Scenario, id: &str) -> Result<(), HarnessError> {
    let (status, reply) = edit(s, id, json!({"prs": ["#1"]})).await?;
    assert_eq!(status, 200, "{reply}");
    Ok(())
}

/// A new PR cannot be linked while GitHub cannot answer.
async fn unlinkable(s: &Scenario, id: &str) -> Result<(), HarnessError> {
    let (status, reply) = edit(s, id, json!({"prs": ["#1", "#3"]})).await?;
    assert_eq!(status, 503, "{reply}");
    assert_eq!(reply["error"]["code"], "git_hosting_unavailable");
    Ok(())
}

/// The local answer comes at once.
async fn at_once(s: &Scenario, project: &str) -> Result<Value, HarnessError> {
    let started = Instant::now();
    let reply = answer(s, project, false).await?;
    butler_e2e::assert_wall_clock_budget!(
        started.elapsed(),
        Duration::from_secs(1),
        "the local answer waited for GitHub"
    );
    Ok(reply)
}

/// The states of the last answer stay, with `problem`.
fn kept(reply: &Value, problem: &str) {
    assert_eq!(
        states_of(reply),
        expected(&[("topic", "open"), ("1", "open")]),
        "{reply}"
    );
    assert_eq!(reply["hosting"], hosting(true, true, Some(problem)));
}

/// A client that goes away stops the run it was waiting for.
async fn disconnected(
    s: &Scenario,
    fake: &Fake,
    project: &str,
    world: &Value,
) -> Result<(), HarnessError> {
    fake.serve("hang", world)?;
    let before = fake.runs().len();
    tokio::select! {
        reply = answer(s, project, true) => panic!("answered before leaving: {reply:?}"),
        () = async {
            fake.started(before + 1).await;
            tokio::time::sleep(Duration::from_millis(300)).await;
        } => {}
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    let beats = fake.beats();
    assert!(beats > 0, "the run never hung");
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(fake.beats(), beats, "gh outlived its client");
    fake.serve("ok", world)?;
    let after = answer(s, project, true).await?;
    assert_eq!(
        states_of(&after),
        expected(&[("topic", "open"), ("1", "open")])
    );
    assert_eq!(after["hosting"], hosting(true, true, None));
    Ok(())
}

/// `gh` hangs: the local answer does not wait for it.
async fn hanging(
    s: &Scenario,
    fake: &Fake,
    project: &str,
    world: &Value,
) -> Result<(), HarnessError> {
    fake.serve("hang", world)?;
    let before = fake.runs().len();
    let meanwhile = async {
        let deadline = Instant::now() + Duration::from_secs(30);
        while fake.runs().len() == before {
            assert!(Instant::now() < deadline, "gh never started");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        at_once(s, project).await
    };
    let (asked, local) = tokio::join!(answer(s, project, true), meanwhile);
    assert_eq!(
        states_of(&local?),
        expected(&[("topic", "open"), ("1", "open")])
    );
    kept(&asked?, "unavailable");
    Ok(())
}

/// After 429 nothing runs until `retry-after` has passed.
async fn limited(
    s: &Scenario,
    fake: &Fake,
    (project, id): (&str, &str),
    world: &Value,
) -> Result<(), HarnessError> {
    let pause = Duration::from_secs(30);
    let limit = json!({"status": 429, "headers": {"retry-after": "30"}});
    fake.serve(limit, world)?;
    kept(&answer(s, project, true).await?, "limited");
    let answered = Instant::now();
    fake.serve("ok", world)?;
    let runs = fake.runs().len();
    kept(&answer(s, project, true).await?, "limited");
    unlinkable(s, id).await?;
    assert_eq!(fake.runs().len(), runs, "gh ran during the pause");
    kept(&at_once(s, project).await?, "limited");
    tokio::time::sleep((pause + Duration::from_secs(1)).saturating_sub(answered.elapsed())).await;
    let after = answer(s, project, true).await?;
    assert_eq!(after["hosting"], hosting(true, true, None));
    assert!(fake.runs().len() > runs, "gh did not run after the pause");
    Ok(())
}

#[tokio::test]
async fn gh_16_failures_keep_the_last_states() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (setup, fake) = setup("GL-16")?;
    let mut s = setup.start().await?;
    enable(&s, true).await?;
    let (project_id, id, world) = linked(&s).await?;
    fake.serve("ok", &world)?;
    link_first(&s, &id).await?;
    // What GitHub answered is kept in memory only.
    s.restart().await?;
    let unasked = answer(&s, &project_id, false).await?;
    assert_eq!(
        states_of(&unasked),
        expected(&[("topic", "working"), ("1", "null")])
    );

    fake.serve("signed_out", &world)?;
    let never = answer(&s, &project_id, true).await?;
    assert_eq!(
        states_of(&never),
        expected(&[("topic", "working"), ("1", "unknown")])
    );
    assert_eq!(never["hosting"], hosting(true, true, Some("signed_out")));
    assert_eq!(at_once(&s, &project_id).await?, never);
    fake.serve("ok", &world)?;
    let recovered = answer(&s, &project_id, true).await?;
    assert_eq!(
        states_of(&recovered),
        expected(&[("topic", "open"), ("1", "open")])
    );
    assert_eq!(recovered["hosting"], hosting(true, true, None));

    disconnected(&s, &fake, &project_id, &world).await?;
    hanging(&s, &fake, &project_id, &world).await?;
    fake.serve("huge", &world)?;
    unlinkable(&s, &id).await?;
    kept(&answer(&s, &project_id, true).await?, "unavailable");
    kept(&at_once(&s, &project_id).await?, "unavailable");
    limited(&s, &fake, (&project_id, &id), &world).await?;
    s.finish().await
}

#[tokio::test]
async fn gh_16_gh_not_installed() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        butler_platform::command_sandbox::POSIX_SHELL,
        "this scenario wraps Git in a POSIX shell script"
    );
    // A PATH with Git only, and no login shell that could add the host's `gh`.
    let (setup, fake) = setup("GL-16-MISSING")?;
    let root = setup.sandbox.root.clone();
    let tools = root.join("git-only");
    std::fs::create_dir_all(&tools)?;
    script(&tools.join("git"), &["exec /usr/bin/git \"$@\""])?;
    let bin = root.join("gh-bin");
    let path = format!("{}:{}", slash(&bin), slash(&tools));
    let shell = slash(&root.join("no-shell"));
    let mut s = setup.env("PATH", path).env("SHELL", shell).start().await?;
    enable(&s, true).await?;
    let (project_id, id, world) = linked(&s).await?;
    fake.serve("ok", &world)?;
    link_first(&s, &id).await?;
    let asked = answer(&s, &project_id, true).await?;
    assert_eq!(asked["hosting"], hosting(true, true, None), "{asked}");

    std::fs::remove_file(bin.join("gh"))?;
    kept(&answer(&s, &project_id, true).await?, "not_installed");
    kept(&at_once(&s, &project_id).await?, "not_installed");
    unlinkable(&s, &id).await?;
    s.restart().await?;
    let never = answer(&s, &project_id, true).await?;
    assert_eq!(
        states_of(&never),
        expected(&[("topic", "working"), ("1", "unknown")])
    );
    assert_eq!(never["hosting"], hosting(true, true, Some("not_installed")));
    s.finish().await
}

#[tokio::test]
async fn gh_17_an_invisible_repository_hides_only_its_own() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (setup, fake) = setup("GL-17")?;
    let s = setup.start().await?;
    enable(&s, true).await?;
    let (project_id, id, mut world) = linked(&s).await?;
    let oid = "1".repeat(40);
    world["acme/secret"] = repository(json!({}), json!([pull(7, "Hidden", "one", &oid)]));
    fake.serve("ok", &world)?;
    let prs = ["#1", "https://github.com/acme/secret/pull/7"];
    let (status, reply) = edit(&s, &id, json!({"prs": prs})).await?;
    assert_eq!(status, 200, "{reply}");
    world["acme/secret"]["visible"] = false.into();
    fake.serve("ok", &world)?;
    let now = answer(&s, &project_id, true).await?;
    assert_eq!(
        states_of(&now),
        expected(&[("topic", "open"), ("1", "open"), ("7", "no_access")]),
        "{now}"
    );
    assert_eq!(now["hosting"], hosting(true, true, None));
    s.finish().await
}

fn failing(field: &str, pathless: bool) -> Value {
    json!({"type": "SERVICE_UNAVAILABLE", "field": field, "pathless": pathless})
}

/// Asks again over `world` with `errors`; the states, with no problem.
async fn asked_with(
    s: &Scenario,
    fake: &Fake,
    project: &str,
    world: &Value,
    errors: Value,
) -> Result<BTreeMap<String, String>, HarnessError> {
    fake.serve("ok", world)?;
    fake.amend("errors", errors)?;
    let reply = answer(s, project, true).await?;
    assert_eq!(reply["hosting"], hosting(true, true, None), "{reply}");
    Ok(states_of(&reply))
}

/// Below 1000 points the answer is used and nothing runs until the reset.
async fn low_on_points(
    s: &Scenario,
    fake: &Fake,
    project: &str,
    world: &Value,
) -> Result<(), HarnessError> {
    let pause = Duration::from_secs(30);
    let reset = (chrono::Utc::now() + pause).to_rfc3339();
    let asked = Instant::now();
    fake.serve("ok", world)?;
    fake.amend("rate", json!({"remaining": 999, "resetAt": reset}))?;
    let before = fake.runs().len();
    let low = answer(s, project, true).await?;
    assert_eq!(states_of(&low)["1"], "closed", "{low}");
    fake.serve("ok", world)?;
    let held = answer(s, project, true).await?;
    assert_eq!(held["hosting"], hosting(true, true, Some("limited")));
    assert_eq!(fake.runs().len(), before + 1, "gh ran during the pause");
    tokio::time::sleep((pause + Duration::from_secs(1)).saturating_sub(asked.elapsed())).await;
    let after = answer(s, project, true).await?;
    assert_eq!(after["hosting"], hosting(true, true, None), "{after}");
    assert!(
        fake.runs().len() > before + 1,
        "gh did not run after the reset"
    );
    Ok(())
}

#[tokio::test]
async fn gh_16_partial_errors_keep_what_was_known() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (setup, fake) = setup("GL-16-PARTIAL")?;
    let mut s = setup.start().await?;
    enable(&s, true).await?;
    let (project_id, id, mut world) = linked(&s).await?;
    // `topic` has no pull request and is merged by the host's comparison.
    let tip = world["acme/shop"]["branches"]["topic"].clone();
    let tip = tip.as_str().unwrap();
    world["acme/shop"]["pulls"] = json!([pull(1, "First", "elsewhere", tip)]);
    world["acme/shop"]["ahead"] = json!({"topic": 0});
    fake.serve("ok", &world)?;
    link_first(&s, &id).await?;
    let known = expected(&[("topic", "merged"), ("1", "open")]);
    assert_eq!(
        asked_with(&s, &fake, &project_id, &world, json!([])).await?,
        known
    );

    world["acme/shop"]["pulls"][0]["state"] = "CLOSED".into();
    let errors = json!([failing("compare", false), failing("pullRequest", false)]);
    let kept = asked_with(&s, &fake, &project_id, &world, errors).await?;
    assert_eq!(kept, known, "field errors changed what was known");
    let errors = json!([failing("pullRequest", true)]);
    let kept = asked_with(&s, &fake, &project_id, &world, errors).await?;
    assert_eq!(
        kept, known,
        "an error without a path changed what was known"
    );

    s.restart().await?;
    let errors = json!([failing("pullRequest", false)]);
    let never = asked_with(&s, &fake, &project_id, &world, errors).await?;
    assert_eq!(never["1"], "unknown", "{never:?}");
    low_on_points(&s, &fake, &project_id, &world).await?;
    s.finish().await
}

/// 100 pushed branches whose names make the query larger than a pipe holds.
fn long_branches(repo: &Path) -> Result<Vec<String>, HarnessError> {
    branch_with_commit(repo, "side");
    let tip = rev(repo, "side");
    let names: Vec<String> = (0..100)
        .map(|n| format!("long-{n:03}-{}/{}", "x".repeat(200), "y".repeat(200)))
        .collect();
    let mut refs = String::new();
    for name in &names {
        for prefix in ["heads", "remotes/origin"] {
            writeln!(refs, "create refs/{prefix}/{name} {tip}").unwrap();
        }
    }
    let mut child = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["update-ref", "--stdin"])
        .stdin(Stdio::piped())
        .spawn()?;
    child.stdin.take().unwrap().write_all(refs.as_bytes())?;
    assert!(child.wait()?.success(), "update-ref failed");
    Ok(names)
}

#[tokio::test]
async fn gh_16_signed_out_before_reading_input() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (setup, fake) = setup("GL-16-UNREAD")?;
    let s = setup.start().await?;
    enable(&s, true).await?;
    let (project_id, repo) = hosted(&s, "Unread", SHOP).await?;
    for (n, names) in long_branches(&repo)?.chunks(20).enumerate() {
        let body = json!({"title": format!("Epic {n}"), "branches": names});
        create(&s, &project_id, body).await?;
    }
    answer(&s, &project_id, false).await?;
    let world = json!({"acme/shop": repository(json!({}), json!([]))});
    fake.serve("signed_out_unread", &world)?;
    let refused = answer(&s, &project_id, true).await?;
    assert_eq!(
        refused["hosting"],
        hosting(true, true, Some("signed_out")),
        "{}",
        refused["hosting"]
    );
    fake.serve("ok", &world)?;
    answer(&s, &project_id, true).await?;
    let runs = fake.runs();
    let sent = runs[1]["stdin"].as_str().unwrap().len();
    assert!(sent > 64 * 1024, "{sent} bytes fit in a pipe");
    s.finish().await
}
