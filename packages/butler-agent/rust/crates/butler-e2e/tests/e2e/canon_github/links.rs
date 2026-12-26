//! Linking pull requests to epics.
use super::*;

/// The edit is refused with `code` and leaves the epic's links as they were.
async fn refused(
    s: &Scenario,
    id: &str,
    text: &str,
    status: u16,
    code: &str,
) -> Result<(), HarnessError> {
    let before = epic(s, id).await?["git"].clone();
    let (got, reply) = edit(s, id, json!({"prs": [text]})).await?;
    assert_eq!(
        (got, reply["error"]["code"].as_str()),
        (status, Some(code)),
        "{text}: {reply}"
    );
    assert_eq!(epic(s, id).await?["git"], before, "{text}");
    Ok(())
}

fn world() -> Value {
    let oid = "1".repeat(40);
    let pulls = json!([
        pull(1, "First", "one", &oid),
        pull(2, "Second", "two", &oid)
    ]);
    let mut secret = repository(json!({}), json!([pull(1, "Hidden", "one", &oid)]));
    secret["visible"] = false.into();
    json!({"Acme/Shop": repository(json!({}), pulls), "Acme/Secret": secret})
}

/// `#n` needs an origin on GitHub.
async fn without_github_origin(s: &Scenario) -> Result<(), HarnessError> {
    let (bare, folder) = project(s, "No Origin").await?;
    init_repository(&folder)?;
    let (elsewhere, _) = hosted(s, "Elsewhere", "https://gitlab.com/acme/shop.git").await?;
    for project_id in [bare, elsewhere] {
        let epic = create(s, &project_id, json!({"title": "Lone"})).await?;
        let id = epic["id"].as_str().unwrap();
        refused(s, id, "#1", 400, "git_ref_not_found").await?;
    }
    Ok(())
}

/// An old name of a renamed repository and its new address are one link.
async fn renamed(s: &Scenario, fake: &Fake) -> Result<(), HarnessError> {
    let mut world = world();
    let oid = "1".repeat(40);
    let pulls = world["Acme/Shop"]["pulls"].as_array_mut().unwrap();
    pulls.push(pull(5, "Fifth", "five", &oid));
    world["acme/old-shop"] = json!({"renamed_to": "Acme/Shop"});
    fake.serve("ok", &world)?;
    let url = "https://github.com/acme/old-shop.git";
    let (project_id, _) = hosted(s, "Renamed", url).await?;
    let id = create(s, &project_id, json!({"title": "Renamed"})).await?["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let one = json!([pr_link("Acme/Shop", 5)]);
    let both = json!(["#5", "https://github.com/acme/shop/pull/5"]);
    for prs in [both, json!(["github.com/Acme/Shop#5", "#5"]), json!(["#5"])] {
        let (status, reply) = edit(s, &id, json!({"prs": prs})).await?;
        assert_eq!(status, 200, "{prs}: {reply}");
        assert_eq!(reply["git"], one, "{prs}");
    }
    Ok(())
}

#[tokio::test]
async fn gh_11_pull_requests_are_linked_by_url_number_and_listing() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (setup, fake) = setup("GL-11")?;
    let s = setup.start().await?;
    fake.serve("ok", &world())?;
    let (project_id, _) = hosted(&s, "Linked Pulls", SHOP).await?;
    let epic_data = create(&s, &project_id, json!({"title": "Pulls"})).await?;
    let id = epic_data["id"].as_str().unwrap();
    let url = "https://github.com/acme/shop/pull/1";
    assert_eq!(s.gw.settings().await?[SETTING], false);
    refused(&s, id, url, 400, "git_hosting_off").await?;
    refused(&s, id, "#1", 400, "git_hosting_off").await?;
    assert_eq!(
        fake.runs(),
        Vec::<Value>::new(),
        "gh ran with the setting off"
    );

    enable(&s, true).await?;
    let long = "http://www.github.com/acme/shop/pull/1/files?diff=split#top";
    let (status, linked) = edit(&s, id, json!({"prs": [long]})).await?;
    assert_eq!(status, 200, "{linked}");
    assert_eq!(linked["git"], json!([pr_link("Acme/Shop", 1)]));
    let both = json!([pr_link("Acme/Shop", 1), pr_link("Acme/Shop", 2)]);
    let body = json!({"prs": ["github.com/Acme/Shop#1", "#2"]});
    let (status, linked) = edit(&s, id, body).await?;
    assert_eq!(status, 200, "{linked}");
    assert_eq!(linked["git"], both);
    assert_eq!(card(&s, &project_id, id).await?["git"], both);

    for text in [
        "https://gitlab.com/acme/shop/pull/1",
        "https://github.com/acme/shop/issues/1",
        "acme/shop#1",
        "#one",
    ] {
        refused(&s, id, text, 400, "invalid_git_link").await?;
    }
    for text in [
        "https://github.com/acme/shop/pull/999",
        "#999",
        "https://github.com/acme/secret/pull/1",
    ] {
        refused(&s, id, text, 400, "git_ref_not_found").await?;
    }
    let many: Vec<String> = (1..=21).map(|n| format!("#{n}")).collect();
    let (status, reply) = edit(&s, id, json!({"prs": many})).await?;
    assert_eq!(status, 400, "{reply}");
    assert_eq!(epic(&s, id).await?["git"], both);
    without_github_origin(&s).await?;
    renamed(&s, &fake).await?;
    fake.serve("ok", &world())?;
    let body = json!({"title": "Born linked", "prs": [url]});
    let born = create(&s, &project_id, body).await?;
    assert_eq!(born["git"], json!([pr_link("Acme/Shop", 1)]));

    // Links already on the epic are kept without asking GitHub.
    let listed = json!({"prs": ["github.com/Acme/Shop#1", "github.com/Acme/Shop#2"]});
    for on in [true, false] {
        enable(&s, on).await?;
        let before = fake.runs().len();
        let (status, kept) = edit(&s, id, listed.clone()).await?;
        assert_eq!(status, 200, "{kept}");
        assert_eq!(kept["git"], both);
        assert_eq!(fake.runs().len(), before, "gh ran for stored links");
    }
    refused(&s, id, "#3", 400, "git_hosting_off").await?;
    let (status, unlinked) = edit(&s, id, json!({"prs": []})).await?;
    assert_eq!(status, 200, "{unlinked}");
    assert!(unlinked.get("git").is_none(), "{unlinked}");
    s.finish().await
}
