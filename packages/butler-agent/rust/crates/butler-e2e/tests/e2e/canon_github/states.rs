//! Branch states from the local repository and GitHub together.
use super::*;
use std::time::Duration;

const NAMES: [&str; 8] = [
    "open-pr",
    "draft-pr",
    "squashed",
    "closed-pr",
    "reused",
    "after-merge",
    "direct",
    "closed-merged",
];

/// One commit of its own per branch, all pushed, and `based` beside them.
fn repository_of_cases(repo: &Path) -> BTreeMap<&'static str, String> {
    NAMES
        .into_iter()
        .chain(["based"])
        .map(|name| {
            branch_with_commit(repo, name);
            publish(repo, name);
            (name, rev(repo, name))
        })
        .collect()
}

/// What GitHub holds after every case happened.
fn world(tips: &BTreeMap<&'static str, String>) -> Value {
    let of = |number: u64, name: &str| pull(number, &format!("{name} title"), name, &tips[name]);
    let mut draft = of(2, "draft-pr");
    draft["isDraft"] = true.into();
    let mut reused = closed(of(5, "reused"), "MERGED");
    reused["headRefOid"] = "1".repeat(40).into();
    reused["closedAt"] = "2000-01-01T00:00:00Z".into();
    let mut based = of(9, "based");
    // A direction override in the base branch's name.
    based["baseRefName"] = "rele\u{202e}ase".into();
    let pulls = json!([
        of(1, "open-pr"),
        draft,
        closed(of(3, "squashed"), "MERGED"),
        closed(of(4, "closed-pr"), "CLOSED"),
        reused,
        closed(of(6, "after-merge"), "MERGED"),
        closed(of(7, "closed-merged"), "CLOSED"),
        based,
    ]);
    let mut branches = json!({});
    for name in [
        "open-pr",
        "draft-pr",
        "closed-pr",
        "reused",
        "direct",
        "based",
    ] {
        branches[name] = tips[name].clone().into();
    }
    let mut shop = repository(branches, pulls);
    shop["commits"] = tips.values().cloned().collect();
    let mut ahead = json!({"direct": 0});
    for name in ["closed-pr", "reused", "closed-merged"] {
        ahead[name] = 1.into();
        ahead[&tips[name]] = 1.into();
    }
    shop["ahead"] = ahead;
    json!({"acme/shop": shop})
}

/// The entry of a branch whose state comes from a pull request.
fn from_pull(epic_id: &str, name: &str, state: &str, number: u64, base: Option<&str>) -> Value {
    json!({
        "epic_id": epic_id, "kind": "branch", "repo": "", "ref": name,
        "title": format!("{name} title"), "state": state,
        "pull": {"number": number, "repo": "github.com/acme/shop", "base": base},
    })
}

#[tokio::test]
async fn gh_12_branch_states_follow_github() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (setup, fake) = setup("GL-12")?;
    let s = setup.start().await?;
    enable(&s, true).await?;
    let (project_id, repo) = hosted(&s, "Hosted States", SHOP).await?;
    let tips = repository_of_cases(&repo);
    let branches: Vec<&&str> = tips.keys().collect();
    let body = json!({"title": "Cases", "branches": branches});
    let epic_data = create(&s, &project_id, body).await?;
    let id = epic_data["id"].as_str().unwrap();
    answer(&s, &project_id, false).await?;

    // The host deleted the squash-merged heads and a fetch pruned them.
    for name in ["squashed", "after-merge"] {
        let remote = format!("refs/remotes/origin/{name}");
        git(&repo, &["update-ref", "-d", &remote]);
    }
    git(&repo, &["checkout", "-q", "after-merge"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "later"]);
    git(&repo, &["checkout", "-q", "main"]);
    merge(&repo, "closed-merged");
    fake.serve("ok", &world(&tips))?;

    let now = answer(&s, &project_id, true).await?;
    assert_eq!(
        states_of(&now),
        expected(&[
            ("open-pr", "open"),
            ("draft-pr", "draft"),
            ("squashed", "merged"),
            ("closed-pr", "closed"),
            ("reused", "working"),
            ("after-merge", "working"),
            ("direct", "merged"),
            ("closed-merged", "merged"),
            ("based", "open"),
        ]),
        "{now}"
    );
    for (name, state, number, base) in [
        ("open-pr", "open", 1, None),
        ("draft-pr", "draft", 2, None),
        ("squashed", "merged", 3, None),
        ("closed-pr", "closed", 4, None),
        ("based", "open", 9, Some("release")),
    ] {
        let wanted = from_pull(id, name, state, number, base);
        assert_eq!(entry(&now, name), &wanted);
    }
    for name in ["reused", "direct"] {
        assert_eq!(entry(&now, name)["pull"], Value::Null, "{name}");
    }
    assert_eq!(now["hosting"], hosting(true, true, None));
    assert_eq!(answer(&s, &project_id, false).await?, now);
    linked_while_waiting(&s, &project_id, &repo).await?;
    commits(&s, &fake).await?;
    fork(&s, &fake).await?;
    s.finish().await
}

/// The remote answer reads the folder as it is after the host answered.
async fn linked_while_waiting(
    s: &Scenario,
    project: &str,
    repo: &Path,
) -> Result<(), HarnessError> {
    let (now, late) = tokio::join!(answer(s, project, true), async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        branch_with_commit(repo, "late");
        publish(repo, "late");
        create(s, project, json!({"title": "Late", "branches": ["late"]})).await
    });
    late?;
    let now = now?;
    assert_eq!(entry(&now, "late")["state"], "working", "{now}");
    Ok(())
}

/// Commits: merged by a squash, merged by the host's comparison, unmerged.
async fn commits(s: &Scenario, fake: &Fake) -> Result<(), HarnessError> {
    let (project_id, repo) = hosted(s, "Hosted Commits", SHOP).await?;
    let [squashed, compared, working] = ["c-squashed", "c-compared", "c-working"].map(|name| {
        branch_with_commit(&repo, name);
        publish(&repo, name);
        rev(&repo, name)
    });
    let body = json!({"title": "Commits", "commits": [squashed, compared, working]});
    create(s, &project_id, body).await?;
    let mut shop = repository(json!({}), json!([]));
    shop["commits"] = json!([squashed, compared, working]);
    shop["merged_commits"] = json!([squashed]);
    let mut ahead = json!({});
    ahead[&squashed] = 1.into();
    ahead[&compared] = 0.into();
    ahead[&working] = 1.into();
    shop["ahead"] = ahead;
    fake.serve("ok", &json!({"acme/shop": shop}))?;
    answer(s, &project_id, false).await?;
    let now = answer(s, &project_id, true).await?;
    let wanted = expected(&[
        (&squashed, "merged"),
        (&compared, "merged"),
        (&working, "working"),
    ]);
    assert_eq!(states_of(&now), wanted, "{now}");
    Ok(())
}

/// A fork's branches with their pull requests in the parent repository.
async fn fork(s: &Scenario, fake: &Fake) -> Result<(), HarnessError> {
    let url = "https://github.com/me/shop.git";
    let (project_id, repo) = hosted(s, "Forked", url).await?;
    let [tip, too] = ["forked", "forked-too"].map(|name| {
        branch_with_commit(&repo, name);
        publish(&repo, name);
        rev(&repo, name)
    });
    let body = json!({"title": "Fork", "branches": ["forked", "forked-too"]});
    let id = create(s, &project_id, body).await?["id"].clone();
    let mine = |number: u64, name: &str, oid: &str| {
        let mut pull = pull(number, &format!("{name} title"), name, oid);
        pull["headRepository"] = "me/shop".into();
        pull
    };
    // The same branch name from somebody else's fork, updated later.
    let mut other = pull(10, "other title", "forked", &tip);
    other["headRepository"] = "other/shop".into();
    other["updatedAt"] = "2026-06-01T00:00:00Z".into();
    let pulls = json!([mine(8, "forked", &tip), mine(11, "forked-too", &too), other]);
    let mut fork = repository(json!({"forked": tip, "forked-too": too}), json!([]));
    fork["parent"] = "acme/shop".into();
    let world = json!({
        "me/shop": fork,
        "acme/shop": repository(json!({}), pulls),
        "other/shop": repository(json!({}), json!([])),
    });
    fake.serve("ok", &world)?;
    let id = id.as_str().unwrap();
    let wanted = [
        from_pull(id, "forked", "open", 8, None),
        from_pull(id, "forked-too", "open", 11, None),
    ];
    let now = answer(s, &project_id, true).await?;
    assert_eq!(entry(&now, "forked"), &wanted[0], "{now}");
    assert_eq!(entry(&now, "forked-too"), &wanted[1], "{now}");

    // One lookup in the parent fails: the null takes the whole parent with it.
    let error = json!({"type": "SERVICE_UNAVAILABLE", "field": "pullRequests",
        "repository": "acme/shop", "arguments": {"headRefName": "forked-too"}});
    fake.amend("errors", json!([error]))?;
    let partial = answer(s, &project_id, true).await?;
    assert_eq!(entry(&partial, "forked"), &wanted[0], "{partial}");
    assert_eq!(entry(&partial, "forked-too"), &wanted[1], "{partial}");
    Ok(())
}
