use super::*;
use butler_canon::store;

pub(super) async fn seed_spec(
    s: &mut Scenario,
    epic: &str,
    project: &str,
) -> Result<(), HarnessError> {
    s.agent.terminate().await?;
    let mut db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let tx = store::Transaction::new(db.transaction()?).map_err(|error| store_error(&error))?;
    let ctx = store::Context {
        now: 1,
        actor: json!({"person":"app-user","via":"app"}),
    };
    let node = store::NewSpecNode {
        id: "shared-spec".into(),
        scope_kind: butler_canon::work_types::ScopeKind::Project,
        scope_ref: project.into(),
        epic_id: Some(epic.into()),
        parent_node_id: None,
        concern_id: "Shared design".into(),
    };
    store::create_spec_node(
        &tx,
        &ctx,
        &node,
        &store::Registration::Canon(store::UserAct::new("app-user")),
    )
    .map_err(|error| store_error(&error))?;
    tx.commit()?;
    drop(db);
    s.restart().await
}
#[tokio::test]
async fn cn_11_mcp_updates_comments_creates_and_proposes() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = Setup::new("CN-11")?.data_folder_token().start().await?;
    let project = project(&s).await?;
    trust(&s).await?;
    let created=call(&s,"canon_create_epic",json!({"project":"Canon MCP","title":"External design","description":"Shared","assign_to_me":true})).await?;
    assert!(created["error"].is_null(), "{created}");
    let id = created["id"].as_str().unwrap().to_owned();
    assert!(created["plan"].is_null());
    assert_eq!(created["assignee"], "app-user");
    let app = s.gw.get(&format!("/canon/epics/{id}")).await?;
    assert_eq!(app.data()["origin"], "mcp");
    let updated = call(
        &s,
        "canon_update_epic_status",
        json!({"epic_id":id,"expected_revision":created["revision"],"status":"in_progress"}),
    )
    .await?;
    assert_eq!(updated["status"], "in_progress");
    let app = s.gw.get(&format!("/canon/epics/{id}")).await?;
    assert_eq!(app.data()["activity"][0]["from"], "planned");
    assert_eq!(app.data()["activity"][0]["to"], "in_progress");
    assert!(updated["activity"][0].get("from").is_none());
    assert!(updated["activity"][0].get("to").is_none());
    assert!(updated["activity"][0]["body"].is_null());
    let conflict = call(
        &s,
        "canon_update_epic_status",
        json!({"epic_id":id,"expected_revision":created["revision"],"status":"done"}),
    )
    .await?;
    assert_eq!(conflict["error"]["code"], "conflict");
    assert_eq!(
        conflict["error"]["current"]["revision"],
        updated["revision"]
    );
    let comment = call(
        &s,
        "canon_comment_epic",
        json!({"epic_id":id,"body":"Decision\nFull explanation"}),
    )
    .await?;
    assert_eq!(comment["activity"][0]["summary"], "Decision");
    assert_eq!(comment["activity"][0]["body"], "Decision\nFull explanation");
    seed_spec(&mut s, &id, &project).await?;
    let specs = call(&s, "canon_get_spec", json!({"epic_id":id})).await?;
    let spec = &specs["specs"][0];
    let proposal=call(&s,"canon_propose_spec_change",json!({"spec_id":spec["id"],"base_revision":spec["revision"],"body":"# Changed design","summary":"Review design"})).await?;
    assert_eq!(proposal["outcome"], "applied", "{proposal}");
    let specs = call(&s, "canon_get_spec", json!({"spec_id":spec["id"]})).await?;
    let spec = &specs["specs"][0];
    assert_eq!(spec["body"], "# Changed design");
    assert!(spec["revision"].as_i64().unwrap() > 0);
    let epic = call(&s, "canon_get_epic", json!({"epic_id":id})).await?;
    for kind in [
        "created",
        "status",
        "comment",
        "proposal_opened",
        "proposal_applied",
    ] {
        assert!(
            epic["activity"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["kind"] == kind),
            "{kind}: {epic}"
        );
    }
    assert_eq!(
        call(
            &s,
            "canon_get_epic",
            json!({"project":project,"issue_number":12})
        )
        .await?["error"]["code"],
        "not_linked"
    );
    s.finish().await
}

#[tokio::test]
async fn cn_12_mcp_creates_and_edits_plans_epics_and_tags() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("CN-12")?.data_folder_token().start().await?;
    let project = project(&s).await?;
    trust(&s).await?;
    let plan = call(
        &s,
        "canon_create_plan",
        json!({"project":"Canon MCP","title":"External plan"}),
    )
    .await?;
    let first = call(
        &s,
        "canon_create_epic",
        json!({"project":project,"title":"First epic","plan_id":plan["id"]}),
    )
    .await?;
    assert_eq!(first["plan"]["id"], plan["id"]);
    let tag = call(
        &s,
        "canon_create_tag",
        json!({"project":project,"name":"Bug","color":"red"}),
    )
    .await?;
    assert_eq!(tag["name"], "Bug");
    let second = call(
        &s,
        "canon_create_epic",
        json!({"project":project,"title":"Backlog epic","tag_ids":[tag["id"]]}),
    )
    .await?;
    assert!(second["plan"].is_null());
    assert_eq!(second["tags"][0]["id"], tag["id"]);
    let id = second["id"].as_str().unwrap();
    let edited = call(&s, "canon_edit_epic", json!({"epic_id":id,"expected_revision":second["revision"],"title":"Edited epic","description":"Updated description","plan_id":plan["id"],"before_id":first["id"]})).await?;
    assert_eq!(edited["title"], "Edited epic");
    assert_eq!(edited["description"], "Updated description");
    let page = call(
        &s,
        "canon_list",
        json!({"project":project,"plan_id":plan["id"]}),
    )
    .await?;
    let mut order: Vec<_> = page["epics"].as_array().unwrap().iter().collect();
    order.sort_by_key(|epic| epic["order"].as_str().unwrap().to_owned());
    let order: Vec<_> = order.iter().map(|epic| &epic["id"]).collect();
    assert_eq!(order, [&json!(id), &first["id"]]);
    let updated = call(
        &s,
        "canon_update_epic_status",
        json!({"epic_id":id,"expected_revision":edited["revision"],"status":"in_progress"}),
    )
    .await?;
    assert_eq!(updated["status"], "in_progress");
    let returned = call(
        &s,
        "canon_edit_epic",
        json!({"epic_id":id,"expected_revision":updated["revision"],"plan_id":null}),
    )
    .await?;
    assert!(returned["error"].is_null(), "{returned}");
    assert!(returned["plan"].is_null());
    let app = s.gw.get(&format!("/canon/epics/{id}")).await?;
    let activity = app.data()["activity"].as_array().unwrap();
    assert_eq!(activity.len(), 5);
    for kind in ["created", "edited", "status"] {
        assert_eq!(activity.iter().filter(|row| row["kind"] == kind).count(), 1);
    }
    let moves: Vec<_> = activity
        .iter()
        .filter(|row| row["kind"] == "moved")
        .collect();
    assert_eq!(moves.len(), 2);
    assert!(moves.iter().any(|row| row["summary"] == "External plan"));
    assert!(moves.iter().any(|row| row["summary"] == ""));
    for row in activity {
        assert_eq!(row["actor"]["via"], "Claude Code");
        assert_eq!(row["actor"]["origin"], "mcp");
    }
    let listed = call(&s, "canon_list", json!({"project":project})).await?;
    let current = listed["plans"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == plan["id"])
        .unwrap()["revision"]
        .as_i64()
        .unwrap();
    let renamed = call(&s, "canon_edit_plan", json!({"plan_id":plan["id"],"expected_revision":current,"title":"Renamed plan","description":"Plan notes","due_on":"2026-12-01"})).await?;
    assert_eq!(renamed["title"], "Renamed plan");
    assert_eq!(renamed["description"], "Plan notes");
    assert_eq!(renamed["revision"], current + 1);
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let (actor, due): (String, Option<String>) = db.query_row(
        "SELECT a.actor_json, p.due_on FROM canon_audit a JOIN canon_plans p ON p.id=a.entity_id WHERE a.entity_kind='plan' AND a.op='edit' AND a.entity_id=?1",
        [plan["id"].as_str().unwrap()],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let actor: Value = serde_json::from_str(&actor)?;
    assert_eq!(actor["via"], "Claude Code");
    assert_eq!(actor["origin"], "mcp");
    assert_eq!(due.as_deref(), Some("2026-12-01"));
    let current =
        call(&s, "canon_get_epic", json!({"epic_id":first["id"]})).await?["revision"].clone();
    let tagged = call(
        &s,
        "canon_edit_epic",
        json!({"epic_id":first["id"],"expected_revision":current,"tag_ids":[tag["id"]]}),
    )
    .await?;
    assert_eq!(tagged["tags"][0]["id"], tag["id"], "{tagged}");
    let app =
        s.gw.get(&format!("/canon/epics/{}", first["id"].as_str().unwrap()))
            .await?;
    let edited: Vec<_> = app.data()["activity"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["kind"] == "edited")
        .collect();
    assert_eq!(edited.len(), 1);
    assert_eq!(edited[0]["actor"]["via"], "Claude Code");
    let tags = call(&s, "canon_list_tags", json!({"project":project})).await?;
    assert_eq!(tags["tags"].as_array().unwrap().len(), 1);
    s.finish().await
}

#[tokio::test]
async fn cn_12_mcp_cancels_and_reopens_an_epic_like_the_app() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("CN-12-CANCEL")?
        .data_folder_token()
        .start()
        .await?;
    let project = project(&s).await?;
    trust(&s).await?;
    let plan = call(
        &s,
        "canon_create_plan",
        json!({"project":project,"title":"Export plan"}),
    )
    .await?;
    let mut ids = Vec::new();
    for title in ["Cancelled by client", "Cancelled in app"] {
        let epic = call(
            &s,
            "canon_create_epic",
            json!({"project":project,"title":title,"plan_id":plan["id"]}),
        )
        .await?;
        let id = epic["id"].as_str().unwrap();
        let proposal = call(
            &s,
            "canon_propose_spec",
            json!({"epic_id":id,"body":"# Export design\n\n- EX-01 CSV opens in a spreadsheet.","summary":"Export design"}),
        )
        .await?;
        assert_eq!(proposal["outcome"], "applied", "{proposal}");
        ids.push(id.to_owned());
    }
    let client_path = format!("/canon/epics/{}", ids[0]);
    let app_path = format!("/canon/epics/{}", ids[1]);
    for (from, to) in [("planned", "cancelled"), ("cancelled", "planned")] {
        let client_before = s.gw.get(&client_path).await?;
        let app_before = s.gw.get(&app_path).await?;
        let updated = call(
            &s,
            "canon_update_epic_status",
            json!({"epic_id":ids[0],"expected_revision":client_before.data()["revision"],"status":to}),
        )
        .await?;
        assert_eq!(updated["status"], to);
        let reply =
            s.gw.patch(
                &app_path,
                json!({"expected_revision":app_before.data()["revision"],"status":to}),
            )
            .await?;
        assert_eq!(reply.status, 200);
        let client_after = s.gw.get(&client_path).await?;
        let app_after = s.gw.get(&app_path).await?;
        for (before, after) in [(&client_before, &client_after), (&app_before, &app_after)] {
            let (before, after) = (before.data(), after.data());
            assert_eq!(after["canon_status"], to);
            assert_eq!(after["revision"], before["revision"].as_i64().unwrap() + 1);
            assert_eq!(after["plan_id"], before["plan_id"]);
            assert_eq!(after["specs"], before["specs"]);
            let activity = after["activity"].as_array().unwrap();
            assert_eq!(
                activity.len(),
                before["activity"].as_array().unwrap().len() + 1
            );
            assert_eq!(activity[0]["kind"], "status");
            assert_eq!(activity[0]["from"], from);
            assert_eq!(activity[0]["to"], to);
        }
        let client_activity = &client_after.data()["activity"][0];
        let app_activity = &app_after.data()["activity"][0];
        assert_eq!(client_activity["summary"], app_activity["summary"]);
        assert_eq!(client_activity["actor"]["via"], "Claude Code");
        assert_eq!(client_activity["actor"]["origin"], "mcp");
        assert_eq!(app_activity["actor"]["via"], "app");
    }
    s.finish().await
}

#[tokio::test]
async fn en_02_mcp_tools_accept_project_name_and_number() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("EN-02")?.data_folder_token().start().await?;
    let id = project(&s).await?;
    let untrusted = call(&s, "canon_get_epic", json!({"epic_id":"Missing/1"})).await?;
    assert_eq!(untrusted["error"]["code"], "trust_pending");
    decide(&s, pending(&s).await?["id"].as_str().unwrap(), "allow").await?;
    let mut epics = Vec::new();
    for (title, number) in [("First", 1), ("Second", 2)] {
        let epic = call(&s, "canon_create_epic", json!({"project":id,"title":title})).await?;
        assert_eq!(epic["number"], number, "{epic}");
        epics.push(epic["id"].clone());
    }
    let listed = call(&s, "canon_list", json!({"project":id})).await?;
    for (epic, number) in epics.iter().zip([1, 2]) {
        let row = listed["epics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == *epic)
            .unwrap();
        assert_eq!(row["number"], number);
    }
    let reference = "Canon MCP/1";
    let found = call(&s, "canon_get_epic", json!({"epic_id":reference})).await?;
    assert_eq!(found["id"], epics[0]);
    let updated = call(
        &s,
        "canon_update_epic_status",
        json!({"epic_id":reference,"expected_revision":found["revision"],"status":"in_progress"}),
    )
    .await?;
    assert_eq!(updated["id"], epics[0]);
    assert_eq!(updated["status"], "in_progress");
    let comment = call(
        &s,
        "canon_comment_epic",
        json!({"epic_id":reference,"body":"Decision"}),
    )
    .await?;
    assert_eq!(comment["id"], epics[0]);
    let proposal = call(
        &s,
        "canon_propose_spec",
        json!({"epic_id":reference,"body":"# Export design","summary":"Export design"}),
    )
    .await?;
    assert_eq!(proposal["outcome"], "applied", "{proposal}");
    let specs = call(&s, "canon_get_spec", json!({"epic_id":reference})).await?;
    assert_eq!(specs["specs"].as_array().unwrap().len(), 1, "{specs}");
    let current = call(&s, "canon_get_epic", json!({"epic_id":epics[0]})).await?;
    assert_eq!(current["specs"].as_array().unwrap().len(), 1, "{current}");
    let moved = call(
        &s,
        "canon_edit_epic",
        json!({"epic_id":reference,"expected_revision":current["revision"],"before_id":"Canon MCP/2"}),
    )
    .await?;
    assert_eq!(moved["id"], epics[0], "{moved}");
    let second = call(&s, "canon_get_epic", json!({"epic_id":epics[1]})).await?;
    assert!(moved["order"].as_str() < second["order"].as_str());
    let by_id = call(&s, "canon_get_epic", json!({"epic_id":format!("{id}/1")})).await?;
    assert_eq!(by_id["id"], epics[0]);
    let missing = call(&s, "canon_get_epic", json!({"epic_id":"Canon MCP/99"})).await?;
    assert_eq!(missing["error"]["code"], "work_model_not_found");
    project(&s).await?;
    let ambiguous = call(&s, "canon_get_epic", json!({"epic_id":reference})).await?;
    assert_eq!(ambiguous["error"]["code"], "invalid_arguments");
    s.finish().await
}

#[tokio::test]
async fn ep_mcp_tools_set_and_clear_priority() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("EP-mcp")?.data_folder_token().start().await?;
    let project = project(&s).await?;
    trust(&s).await?;
    let created = call(
        &s,
        "canon_create_epic",
        json!({"project":project,"title":"Ranked","priority":0}),
    )
    .await?;
    assert_eq!(created["priority"], 0, "{created}");
    let listed = call(&s, "canon_list", json!({"project":project})).await?;
    assert_eq!(listed["epics"][0]["priority"], 0, "{listed}");
    let id = created["id"].as_str().unwrap();
    let mut current = created.clone();
    for priority in [json!(2), Value::Null] {
        current = call(
            &s,
            "canon_edit_epic",
            json!({"epic_id":id,"expected_revision":current["revision"],"priority":priority}),
        )
        .await?;
        assert!(current["error"].is_null(), "{current}");
        assert_eq!(current["priority"], priority);
    }
    let rejected = call(
        &s,
        "canon_edit_epic",
        json!({"epic_id":id,"expected_revision":current["revision"],"priority":8}),
    )
    .await?;
    assert!(
        rejected["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("P0, P1, P2, P3")),
        "{rejected}"
    );
    s.finish().await
}
