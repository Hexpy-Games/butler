//! Git links of a delegated client need their own grant.
use super::*;
use butler_e2e::e2e::git::{git, init_repository, project};

async fn epics(s: &Scenario, project: &str) -> Result<Vec<Value>, HarnessError> {
    let listed = call(s, "canon_list", json!({"project":project})).await?;
    Ok(listed["epics"].as_array().unwrap().clone())
}

#[tokio::test]
async fn gl_07_git_links_need_their_own_grant() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = Setup::new("GL-07")?.data_folder_token().start().await?;
    let (project_id, repo) = project(&s, "Delegated Repo").await?;
    init_repository(&repo)?;
    git(&repo, &["branch", "topic"]);
    git(&repo, &["branch", "other"]);
    let epic =
        s.gw.post(
            &format!("/projects/{project_id}/canon/epics"),
            json!({"title":"Linked","branches":["topic"]}),
        )
        .await?;
    assert_eq!(epic.status, 201, "{}", epic.text);
    let id = epic.data()["id"].as_str().unwrap().to_owned();
    trust(&s).await?;
    let grants = s.gw.get("/canon/mcp-grants").await?;
    let grant = grants.data()["grants"][0].clone();
    let grant_id = grant["id"].as_str().unwrap().to_owned();
    let allowed: Vec<&Value> = grant["requested"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|capability| *capability != "canon.epic.git")
        .collect();
    s.agent.terminate().await?;
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    db.execute(
        "UPDATE canon_mcp_grants SET allowed_json=?2 WHERE id=?1",
        [&grant_id, &json!(allowed).to_string()],
    )?;
    drop(db);
    s.restart().await?;

    let revision = call(&s, "canon_get_epic", json!({"epic_id":id})).await?["revision"].clone();
    let edit = json!({"epic_id":id,"expected_revision":revision,"branches":["other"]});
    let refused = call(&s, "canon_edit_epic", edit).await?;
    assert_eq!(refused["error"]["code"], "trust_pending", "{refused}");
    let create = json!({"project":project_id,"title":"Second","branches":["other"]});
    let refused = call(&s, "canon_create_epic", create).await?;
    assert_eq!(refused["error"]["code"], "trust_pending", "{refused}");
    let read = call(&s, "canon_get_epic", json!({"epic_id":id})).await?;
    assert_eq!(read["revision"], revision);
    assert!(read.get("git").is_none(), "{read}");
    let listed = epics(&s, &project_id).await?;
    assert_eq!(listed.len(), 1);
    assert!(listed[0].get("git").is_none(), "{listed:?}");
    let renamed = call(
        &s,
        "canon_edit_epic",
        json!({"epic_id":id,"expected_revision":revision,"title":"Renamed"}),
    )
    .await?;
    assert_eq!(renamed["title"], "Renamed", "{renamed}");
    for route in ["git", "git/candidates"] {
        let reply =
            s.gw.http()
                .get(format!("{}/projects/{project_id}/canon/{route}", s.gw.base))
                .bearer_auth(&s.gw.token)
                .header("X-Butler-Delegate-Client", "Claude Code")
                .header("X-Butler-Delegate-Client-Name", "claude-code")
                .send()
                .await?;
        assert_eq!(reply.status().as_u16(), 403, "{route}");
    }

    let empty = json!({"project":project_id,"title":"Unlinked","branches":[]});
    let created = call(&s, "canon_create_epic", empty).await?;
    assert!(created["error"].is_null(), "{created}");
    assert_eq!(created["title"], "Unlinked", "{created}");

    decide(&s, &grant_id, "allow").await?;
    let edit = json!({"epic_id":id,"expected_revision":renamed["revision"],"branches":["other"]});
    let linked = call(&s, "canon_edit_epic", edit).await?;
    let links = json!([{"kind":"branch","repo":"","ref":"other"}]);
    assert_eq!(linked["git"], links, "{linked}");
    assert_eq!(epics(&s, &project_id).await?[0]["git"], links);
    let read = call(&s, "canon_get_epic", json!({"epic_id":id})).await?;
    assert_eq!(read["git"], links);
    s.finish().await
}
