//! Pull request titles stay in the App; delegated clients see names only.
use super::*;
use crate::canon_mcp::{call, trust};
use crate::canon_registration::stub;
use butler_e2e::e2e::cassette::Cassette;
use butler_e2e::e2e::gateway::turn_state;

const MARKER: &str = "MARKER-TITLE-9d4e";

/// The model reads the epic and the board; nothing it is sent holds a title.
async fn model_reads(
    s: &Scenario,
    script: &stub::Script,
    project: &str,
    id: &str,
) -> Result<(), HarnessError> {
    let chat =
        s.gw.post("/sessions", json!({"title": "Reading", "kind": "chat"}))
            .await?
            .data()["session"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
    let message = "Read this epic and its board";
    let calls = vec![
        ("canon_read", json!({"view": "epic", "id": id})),
        (
            "canon_read",
            json!({"view": "canon", "project_id": project}),
        ),
    ];
    stub::arm(script, message, calls);
    let (_, turn) = s.turn(&chat, message).await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    let results = stub::results(script);
    assert!(results.len() >= 2, "{results:?}");
    for result in &results {
        assert!(result.get("error").is_none_or(Value::is_null), "{result}");
    }
    let sent = Value::from(script.requests.lock().unwrap().clone()).to_string();
    assert!(!sent.contains(MARKER), "a title reached the model");
    Ok(())
}

/// Whether an MCP tool call was refused, however the refusal is carried.
async fn refused(s: &Scenario, name: &str, args: Value) -> Result<Value, HarnessError> {
    let reply = butler_e2e::e2e::mcp::tool(
        &s.agent.launch,
        &s.sandbox.logs.join(format!("{name}-prs.log")),
        json!({"name": "claude-code", "title": "Claude Code", "version": "0"}),
        name,
        args,
    )
    .await?;
    let text = reply["result"]["content"][0]["text"]
        .as_str()
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .unwrap_or_default();
    assert!(
        !reply["error"].is_null() || reply["result"]["isError"] == true || !text["error"].is_null(),
        "{name} with prs was accepted: {reply}"
    );
    Ok(reply)
}

/// MCP reads the links as names, and cannot write `prs`.
async fn delegated(s: &Scenario, project: &str, id: &str) -> Result<(), HarnessError> {
    trust(s).await?;
    let read = call(s, "canon_get_epic", json!({"epic_id": id})).await?;
    let names = json!([link("branch", "topic"), pr_link("acme/shop", 1)]);
    assert_eq!(read["git"], names, "{read}");
    let listed = call(s, "canon_list", json!({"project": project})).await?;
    assert_eq!(listed["epics"][0]["git"], names, "{listed}");
    assert!(!format!("{read}{listed}").contains(MARKER));

    let prs = json!(["https://github.com/acme/shop/pull/3"]);
    let args = json!({"epic_id": id, "expected_revision": read["revision"], "prs": prs});
    refused(s, "canon_edit_epic", args).await?;
    let args = json!({"project": project, "title": "Delegated", "prs": prs});
    refused(s, "canon_create_epic", args).await?;
    let body = json!({"expected_revision": read["revision"], "prs": prs});
    let headers = [
        ("X-Butler-Delegate-Client", "Claude Code"),
        ("X-Butler-Delegate-Client-Name", "claude-code"),
    ];
    let reply =
        s.gw.send_with(
            reqwest::Method::PATCH,
            &format!("/canon/epics/{id}"),
            Some(body.to_string()),
            Some(&s.gw.token),
            &headers,
        )
        .await?;
    assert_eq!(reply.status, 403, "{}", reply.text);
    let listed = call(s, "canon_list", json!({"project": project})).await?;
    assert_eq!(listed["epics"].as_array().unwrap().len(), 1, "{listed}");
    assert_eq!(listed["epics"][0]["git"], names, "{listed}");
    Ok(())
}

/// Without `canon.epic.git` the links are not there at all.
async fn ungranted(s: &mut Scenario, id: &str) -> Result<(), HarnessError> {
    let grants = s.gw.get("/canon/mcp-grants").await?;
    let grant = grants.data()["grants"][0].clone();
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
        [grant["id"].as_str().unwrap(), &json!(allowed).to_string()],
    )?;
    drop(db);
    s.restart().await?;
    let read = call(s, "canon_get_epic", json!({"epic_id": id})).await?;
    assert!(read.get("git").is_none(), "{read}");
    Ok(())
}

#[tokio::test]
async fn gh_18_titles_stay_in_the_app() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let (setup, fake) = setup("GL-18")?;
    let mut s = setup
        .data_folder_token()
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", url)
        .env("BUTLER_E2E_HOLD_MEMORY_BOOTSTRAP", "1")
        .start()
        .await?;
    butler_e2e::e2e::fixtures::default_project_folder(&s).await?;
    enable(&s, true).await?;
    let (project_id, repo) = hosted(&s, "Private Titles", SHOP).await?;
    branch_with_commit(&repo, "topic");
    publish(&repo, "topic");
    let tip = rev(&repo, "topic");
    let pulls = json!([
        pull(1, &format!("{MARKER} link"), "elsewhere", &tip),
        pull(2, &format!("{MARKER} branch"), "topic", &tip),
        pull(3, &format!("{MARKER} other"), "later", &tip),
    ]);
    let world = json!({"acme/shop": repository(json!({"topic": tip}), pulls)});
    fake.serve("ok", &world)?;
    let body = json!({"title": "Shared", "branches": ["topic"], "prs": ["#1"]});
    let id = create(&s, &project_id, body).await?["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let app = answer(&s, &project_id, true).await?;
    assert_eq!(entry(&app, "1")["title"], format!("{MARKER} link"), "{app}");
    assert_eq!(entry(&app, "topic")["title"], format!("{MARKER} branch"));

    model_reads(&s, &script, &project_id, &id).await?;
    delegated(&s, &project_id, &id).await?;
    let activity = epic(&s, &id).await?["activity"].to_string();
    assert!(!activity.contains(MARKER), "a title is in the activity");
    let events = Value::from(s.gw.events_since(0).await?).to_string();
    assert!(!events.contains(MARKER), "a title is in an event");
    ungranted(&mut s, &id).await?;
    server.abort();
    s.finish().await
}
