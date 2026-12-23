use super::*;

async fn delegated(
    s: &Scenario,
    path: &str,
    name: &str,
    outcome: Option<&str>,
) -> Result<(u16, Value), HarnessError> {
    let url = format!("{}{path}", s.gw.base);
    let request = match outcome {
        Some(outcome) => s.gw.http().post(url).json(&json!({"outcome":outcome})),
        None => s.gw.http().get(url),
    };
    let reply = request
        .bearer_auth(&s.gw.token)
        .header("X-Butler-Delegate-Client", "Claude Code")
        .header("X-Butler-Delegate-Client-Name", name)
        .send()
        .await?;
    Ok((reply.status().as_u16(), reply.json().await?))
}

#[tokio::test]
async fn cn_18_app_approval_applies_exactly_the_request() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = Setup::new("CN-18-APP-APPROVAL")?
        .data_folder_token()
        .start()
        .await?;
    let project = project(&s).await?;
    trust(&s).await?;
    let epic = call(
        &s,
        "canon_create_epic",
        json!({"project":project,"title":"Export"}),
    )
    .await?;
    let original = "# Export\n- EX-01 Open CSV";
    let proposed = "# Export\n- EX-01 Open spreadsheets";
    let created = call(
        &s,
        "canon_propose_spec",
        json!({"epic_id":epic["id"],"body":original,"summary":"Create export spec"}),
    )
    .await?;
    let spec = &created["spec_id"];
    let args = json!({"spec_id":spec,"base_revision":created["revision"],"body":proposed,"summary":"Reword criterion"});
    let waiting = call(&s, "canon_propose_spec_change", args.clone()).await?;
    assert_eq!(waiting["outcome"], "awaiting_approval", "{waiting}");
    let current = call(&s, "canon_get_spec", json!({"spec_id":spec})).await?;
    assert_eq!(current["specs"][0]["body"], original);
    let repeated = call(&s, "canon_propose_spec_change", args).await?;
    assert_eq!(repeated["proposal_id"], waiting["proposal_id"]);
    let id = waiting["proposal_id"].as_str().unwrap();
    let path = format!("/canon/proposals/{id}");
    for outcome in ["accepted", "declined"] {
        let (status, reply) = delegated(&s, &path, "claude-code", Some(outcome)).await?;
        assert_eq!(status, 403);
        assert_eq!(reply["error"]["code"], "permission");
    }
    assert_eq!(
        delegated(&s, &path, "claude-code", None).await?.1["data"]["state"],
        "open"
    );
    assert_eq!(delegated(&s, &path, "another-client", None).await?.0, 403);
    decide(&s, pending(&s).await?["id"].as_str().unwrap(), "allow").await?;
    assert_eq!(delegated(&s, &path, "another-client", None).await?.0, 403);
    let detail =
        s.gw.get(&format!("/canon/epics/{}", epic["id"].as_str().unwrap()))
            .await?;
    let requests = detail.data()["proposals"].as_array().unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["id"], id);
    assert_eq!(requests[0]["current_body"], original);
    assert_eq!(requests[0]["proposed_body"], proposed);
    assert_eq!(requests[0]["approval"]["changed"], json!(["EX-01"]));
    s.restart().await?;
    let pending = call(&s, "canon_get_proposal", json!({"proposal_id":id})).await?;
    assert_eq!(pending["outcome"], "awaiting_approval", "{pending}");
    let board_path = format!("/projects/{project}/canon");
    let board = s.gw.get(&board_path).await?;
    let board = board.data();
    assert_eq!(board["backlog"][0]["id"], epic["id"]);
    assert_eq!(board["backlog"][0]["pending_spec_proposals"], 1);
    let approved = s.gw.post(&path, json!({"outcome":"accepted"})).await?;
    assert_eq!(approved.status, 200, "{}", approved.text);
    let board = s.gw.get(&board_path).await?;
    let board = board.data();
    assert_eq!(board["backlog"][0]["id"], epic["id"]);
    assert!(board["backlog"][0].get("pending_spec_proposals").is_none());
    let current = call(&s, "canon_get_spec", json!({"spec_id":spec})).await?;
    assert_eq!(current["specs"][0]["body"], proposed);
    let applied = call(&s, "canon_get_proposal", json!({"proposal_id":id})).await?;
    assert_eq!(applied["outcome"], "applied", "{applied}");
    assert_eq!(applied["revision"], current["specs"][0]["revision"]);
    assert_ne!(applied["revision"], created["revision"]);
    s.finish().await
}

#[tokio::test]
async fn cn_18_app_decline_applies_nothing() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("CN-18-APP-DECLINE")?
        .data_folder_token()
        .start()
        .await?;
    let project = project(&s).await?;
    trust(&s).await?;
    let epic = call(
        &s,
        "canon_create_epic",
        json!({"project":project,"title":"Export"}),
    )
    .await?;
    let original = "# Export\n- EX-01 Open CSV";
    let created = call(
        &s,
        "canon_propose_spec",
        json!({"epic_id":epic["id"],"body":original,"summary":"Create export spec"}),
    )
    .await?;
    let spec = &created["spec_id"];
    let waiting = call(&s, "canon_propose_spec_change", json!({"spec_id":spec,"base_revision":created["revision"],"body":"# Export\n- EX-01 Open spreadsheets","summary":"Reword criterion"})).await?;
    assert_eq!(waiting["outcome"], "awaiting_approval", "{waiting}");
    let id = waiting["proposal_id"].as_str().unwrap();
    let reply =
        s.gw.post(
            &format!("/canon/proposals/{id}"),
            json!({"outcome":"declined"}),
        )
        .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    let current = call(&s, "canon_get_spec", json!({"spec_id":spec})).await?;
    assert_eq!(current["specs"][0]["body"], original);
    let declined = call(&s, "canon_get_proposal", json!({"proposal_id":id})).await?;
    assert_eq!(declined["outcome"], "declined", "{declined}");
    let detail =
        s.gw.get(&format!("/canon/epics/{}", epic["id"].as_str().unwrap()))
            .await?;
    assert_eq!(detail.data()["proposals"], json!([]));
    s.finish().await
}

#[tokio::test]
async fn cn_18_a_changed_spec_makes_the_request_stale() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("CN-18-STALE")?
        .data_folder_token()
        .start()
        .await?;
    let project = project(&s).await?;
    trust(&s).await?;
    let epic = call(
        &s,
        "canon_create_epic",
        json!({"project":project,"title":"Export"}),
    )
    .await?;
    let original = "# Export\n- EX-01 Open CSV";
    let created = call(
        &s,
        "canon_propose_spec",
        json!({"epic_id":epic["id"],"body":original,"summary":"Create export spec"}),
    )
    .await?;
    let spec = &created["spec_id"];
    let waiting = call(&s, "canon_propose_spec_change", json!({"spec_id":spec,"base_revision":created["revision"],"body":"# Export\n- EX-01 Open spreadsheets","summary":"Reword criterion"})).await?;
    assert_eq!(waiting["outcome"], "awaiting_approval", "{waiting}");
    let newer = format!("{original}\n- EX-02 Include headers");
    let added = call(&s, "canon_propose_spec_change", json!({"spec_id":spec,"base_revision":created["revision"],"body":newer,"summary":"Add headers"})).await?;
    assert_eq!(added["outcome"], "applied", "{added}");
    let id = waiting["proposal_id"].as_str().unwrap();
    let stale = call(&s, "canon_get_proposal", json!({"proposal_id":id})).await?;
    assert_eq!(stale["outcome"], "stale", "{stale}");
    let reply =
        s.gw.post(
            &format!("/canon/proposals/{id}"),
            json!({"outcome":"accepted"}),
        )
        .await?;
    assert_eq!(reply.status, 409, "{}", reply.text);
    let current = call(&s, "canon_get_spec", json!({"spec_id":spec})).await?;
    assert_eq!(current["specs"][0]["body"], newer);
    s.finish().await
}

#[tokio::test]
async fn cn_18_a_new_spec_for_a_closed_epic_waits_for_the_app() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("CN-18-CLOSED-EPIC")?
        .data_folder_token()
        .start()
        .await?;
    let project = project(&s).await?;
    trust(&s).await?;
    let epic = call(
        &s,
        "canon_create_epic",
        json!({"project":project,"title":"Export"}),
    )
    .await?;
    let id = epic["id"].as_str().unwrap();
    let closed = call(
        &s,
        "canon_update_epic_status",
        json!({"epic_id":id,"expected_revision":epic["revision"],"status":"done"}),
    )
    .await?;
    assert_eq!(closed["status"], "done", "{closed}");
    let args =
        json!({"epic_id":id,"body":"# Export\n- EX-01 Open CSV","summary":"Create export spec"});
    let waiting = call(&s, "canon_propose_spec", args.clone()).await?;
    assert_eq!(waiting["outcome"], "awaiting_approval", "{waiting}");
    let reopened = call(
        &s,
        "canon_update_epic_status",
        json!({"epic_id":id,"expected_revision":closed["revision"],"status":"in_progress"}),
    )
    .await?;
    assert_eq!(reopened["status"], "in_progress", "{reopened}");
    let applied = call(&s, "canon_propose_spec", args).await?;
    assert_eq!(applied["outcome"], "applied", "{applied}");
    assert_eq!(applied["proposal_id"], waiting["proposal_id"]);
    let detail = s.gw.get(&format!("/canon/epics/{id}")).await?;
    let specs = detail.data()["specs"].as_array().unwrap();
    assert_eq!(specs.len(), 1);
    assert_eq!(specs[0]["node_id"], applied["spec_id"]);
    assert_eq!(detail.data()["proposals"], json!([]));
    s.finish().await
}
