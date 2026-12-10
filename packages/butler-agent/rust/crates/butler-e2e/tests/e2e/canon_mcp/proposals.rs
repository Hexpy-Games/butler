use super::*;
use butler_canon::store;
async fn proposal(s: &Scenario, revision: &Value, body: &str) -> Result<Value, HarnessError> {
    call(s,"canon_propose_spec_change",json!({"spec_id":"shared-spec","base_revision":revision,"body":body,"summary":"Review changes"})).await
}
#[tokio::test]
async fn cn_11_mcp_proposals_preserve_chat_drafts_and_private_specs() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = Setup::new("CN-11-DRAFTS")?
        .data_folder_token()
        .start()
        .await?;
    let project = project(&s).await?;
    trust(&s).await?;
    let epic = call(
        &s,
        "canon_create_epic",
        json!({"project":project,"title":"Draft separation"}),
    )
    .await?;
    let id = epic["id"].as_str().unwrap();
    writes::seed_spec(&mut s, id, &project).await?;
    s.agent.terminate().await?;
    let mut db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    db.execute("INSERT INTO canon_spec_nodes(node_id,scope_kind,scope_ref,epic_id,concern_id,visibility,lifecycle,source,created_at,updated_at,created_by) VALUES('private-spec','session','private-session',?1,'Private design','private','draft','local',1,1,'{}')",[id])?;
    let tx = store::Transaction::new(db.transaction()?).map_err(|error| store_error(&error))?;
    store::create_canon_proposal(&tx,&store::Context{now:1,actor:json!({"person":"app-user","via":"butler","origin":"chat"})},
        &json!({"id":"conversation-proposal","session_id":"owner","source_turn_id":"turn","source_call_id":"call","project_id":project,"summary":"Conversation draft","created_at":"2026-01-01T00:00:00Z",
            "document":{"changes":[{"op":"spec.edit","id":"shared-spec","expected_revision":0,"body":"Conversation design"}]}})).map_err(|error|store_error(&error))?;
    tx.commit()?;
    drop(db);
    s.restart().await?;
    let first = proposal(&s, &json!(0), "First design").await?;
    assert_eq!(first["outcome"], "applied", "{first}");
    assert_eq!(first["revision"], 2);
    let second = proposal(&s, &json!(0), "Second design").await?;
    assert_eq!(second["error"]["code"], "conflict");
    assert_eq!(second["error"]["current"]["revision"], 2);
    let client = call(&s, "canon_get_epic", json!({"epic_id":id})).await?;
    assert!(!client.to_string().contains("private-spec"));
    let private = s.gw.get("/canon/specs/private-spec").await?;
    assert_eq!(private.status, 404);
    s.agent.terminate().await?;
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let state: String = db.query_row(
        "SELECT state FROM canon_proposals WHERE id='conversation-proposal'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(state, "open");
    drop(db);
    s.finish().await
}

#[tokio::test]
async fn cn_16_mcp_proposes_specs_apply_and_finds_them() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("CN-16")?.data_folder_token().start().await?;
    let project = project(&s).await?;
    trust(&s).await?;
    let epic = call(
        &s,
        "canon_create_epic",
        json!({"project":project,"title":"Export"}),
    )
    .await?;
    let id = epic["id"].as_str().unwrap();
    let invalid = call(
        &s,
        "canon_propose_spec",
        json!({"epic_id":id,"body":"No title","summary":"Export design"}),
    )
    .await?;
    assert!(
        invalid["error"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("must start with")),
        "{invalid}"
    );
    let body = "# Export design\n\n## Format\n- EX-01 CSV opens in a spreadsheet.\n- plain note\n\n```\n- EX-99 not a criterion\n```\n\n## Speed\n* EX-02 Ten thousand rows export without a pause.";
    let first = call(
        &s,
        "canon_propose_spec",
        json!({"epic_id":id,"body":body,"summary":"Export design"}),
    )
    .await?;
    let other_body = "# Other design\n\nSecond";
    let second = call(
        &s,
        "canon_propose_spec",
        json!({"epic_id":id,"body":other_body,"summary":"Other design"}),
    )
    .await?;
    assert_eq!(first["outcome"], "applied", "{first}");
    assert_eq!(second["outcome"], "applied", "{second}");
    let epic = call(&s, "canon_get_epic", json!({"epic_id":id})).await?;
    let specs = epic["specs"].as_array().unwrap();
    assert_eq!(specs.len(), 2);
    let page = call(&s, "canon_list", json!({"project":project})).await?;
    let listed = page["epics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == id)
        .unwrap();
    assert_eq!(listed["specs"].as_array().unwrap().len(), 2);
    let bodies = call(&s, "canon_get_spec", json!({"epic_id":id})).await?;
    assert_eq!(bodies["specs"].as_array().unwrap().len(), 2);
    for (title, body) in [("Export design", body), ("Other design", other_body)] {
        let spec = specs.iter().find(|s| s["title"] == title).unwrap();
        assert!(
            listed["specs"]
                .as_array()
                .unwrap()
                .contains(&json!({"id":spec["id"],"title":title}))
        );
        let found = bodies["specs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == spec["id"])
            .unwrap();
        assert_eq!(found["body"], body);
    }
    let spec = bodies["specs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["title"] == "Export design")
        .unwrap();
    let single = call(&s, "canon_get_spec", json!({"spec_id":spec["id"]})).await?;
    assert_eq!(single["specs"], json!([spec]));
    assert_eq!(
        spec["criteria"],
        json!([
            {"criterion_id":"EX-01","part_id":"Format","text":"CSV opens in a spreadsheet."},
            {"criterion_id":"EX-02","part_id":"Speed","text":"Ten thousand rows export without a pause."}
        ])
    );
    let invalid = call(&s, "canon_propose_spec_change", json!({"spec_id":spec["id"],"base_revision":spec["revision"],"body":"# Export design\n- EX-01 CSV opens in a spreadsheet.\n- EX-01 Repeated criterion.","summary":"Duplicate criteria"})).await?;
    assert!(
        invalid["error"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("duplicate criterion id")),
        "{invalid}"
    );
    let revised = "# Export format\n\n## Format\n- EX-01 CSV opens in a spreadsheet.\n\n## Speed\n- EX-02 Ten thousand rows export without a pause.";
    let edit = call(&s, "canon_propose_spec_change", json!({"spec_id":spec["id"],"base_revision":spec["revision"],"body":revised,"summary":"Revise export"})).await?;
    assert_eq!(edit["outcome"], "applied", "{edit}");
    let updated = call(&s, "canon_get_spec", json!({"spec_id":spec["id"]})).await?;
    assert_eq!(updated["specs"][0]["body"], revised);
    assert_eq!(
        updated["specs"][0]["criteria"],
        json!([
            {"criterion_id":"EX-01","part_id":"Format","text":"CSV opens in a spreadsheet."},
            {"criterion_id":"EX-02","part_id":"Speed","text":"Ten thousand rows export without a pause."}
        ])
    );
    let page = call(&s, "canon_list", json!({"project":project})).await?;
    let listed = page["epics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == id)
        .unwrap();
    assert!(
        listed["specs"]
            .as_array()
            .unwrap()
            .contains(&json!({"id":spec["id"],"title":"Export format"}))
    );
    s.finish().await
}
