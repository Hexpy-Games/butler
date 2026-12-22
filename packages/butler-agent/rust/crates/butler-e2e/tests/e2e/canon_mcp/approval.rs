use super::*;

#[tokio::test]
async fn cn_17_mcp_spec_changes_apply_unless_the_rule_needs_approval() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = Setup::new("CN-17-APPROVAL")?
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
    let original = "# Export design\n- EX-01 Open CSV\n- EX-02 Export rows";
    let created = call(
        &s,
        "canon_propose_spec",
        json!({"epic_id":epic["id"],"body":original,"summary":"Create export spec"}),
    )
    .await?;
    assert_eq!(created["outcome"], "applied", "{created}");
    assert!(created["revision"].is_i64());
    let spec = &created["spec_id"];
    let added_body = format!("{original}\n- EX-03 Include headers");
    let added = call(&s,"canon_propose_spec_change",json!({"spec_id":spec,"base_revision":created["revision"],"body":added_body,"summary":"Add headers"})).await?;
    assert_eq!(added["outcome"], "applied", "{added}");

    let removed_body = "# Export design\n- EX-01 Open CSV\n- EX-03 Include headers";
    let edit = json!({"spec_id":spec,"base_revision":added["revision"],"body":removed_body,"summary":"Remove row criterion"});
    let (declined, requests) =
        call_answering(&s, "canon_propose_spec_change", edit.clone(), "decline").await?;
    assert_eq!(declined["outcome"], "declined", "{declined}");
    assert_eq!(requests.len(), 1);
    let message = requests[0]["params"]["message"].as_str().unwrap();
    assert!(
        message.contains("Export design") && message.contains("EX-02"),
        "{message}"
    );
    let current = call(&s, "canon_get_spec", json!({"spec_id":spec})).await?;
    assert_eq!(current["specs"][0]["body"], added_body);

    let (accepted, _) = call_answering(&s, "canon_propose_spec_change", edit, "accept").await?;
    assert_eq!(accepted["outcome"], "applied", "{accepted}");
    let current = call(&s, "canon_get_spec", json!({"spec_id":spec})).await?;
    assert_eq!(current["specs"][0]["body"], removed_body);

    let refused = call(&s,"canon_propose_spec_change",json!({"spec_id":spec,"base_revision":accepted["revision"],"body":removed_body.replace("Open CSV", "Open spreadsheets"),"summary":"Reword export criterion"})).await?;
    assert_eq!(refused["outcome"], "awaiting_approval", "{refused}");
    let current = call(&s, "canon_get_spec", json!({"spec_id":spec})).await?;
    assert_eq!(current["specs"][0]["body"], removed_body);

    let closed = call(
        &s,
        "canon_update_epic_status",
        json!({"epic_id":epic["id"],"expected_revision":epic["revision"],"status":"done"}),
    )
    .await?;
    assert_eq!(closed["status"], "done", "{closed}");
    let refused = call(&s,"canon_propose_spec_change",json!({"spec_id":spec,"base_revision":accepted["revision"],"body":format!("{removed_body}\n\nExport format notes."),"summary":"Add prose to closed epic"})).await?;
    assert_eq!(refused["outcome"], "awaiting_approval", "{refused}");

    s.agent.terminate().await?;
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let mut stmt =
        db.prepare("SELECT awaits_app FROM canon_proposals WHERE source='mcp' AND state='open'")?;
    let waiting = stmt
        .query_map([], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    assert_eq!(waiting, vec![1]);
    drop(stmt);
    for (proposal, state, by) in [
        (&created, "applied", None),
        (&added, "applied", None),
        (&declined, "cancelled", Some("chat")),
        (&accepted, "applied", Some("chat")),
    ] {
        let row: (String, Option<String>, String) = db.query_row(
            "SELECT state,resolved_by,json_extract(actor_json,'$.via') FROM canon_proposals WHERE id=?1",
            [proposal["proposal_id"].as_str().unwrap()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        assert_eq!(
            (row.0.as_str(), row.1.as_deref(), row.2.as_str()),
            (state, by, "Claude Code")
        );
    }
    let refused: i64 = db.query_row("SELECT count(*) FROM canon_proposals WHERE source='mcp' AND summary='Reword export criterion' AND state='superseded' AND resolved_by IS NULL", [], |r| r.get(0))?;
    assert_eq!(refused, 1);
    drop(db);
    s.finish().await
}

#[tokio::test]
async fn cn_17_startup_applies_safe_leftovers_and_cancels_the_rest() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = Setup::new("CN-17-STARTUP")?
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
    let body = "# Export design\n- EX-01 Open CSV\n- EX-02 Export rows";
    let created = call(
        &s,
        "canon_propose_spec",
        json!({"epic_id":epic["id"],"body":body,"summary":"Create export spec"}),
    )
    .await?;
    let spec = created["spec_id"].as_str().unwrap();
    let added_body = format!("{body}\n- EX-03 Include headers");

    s.agent.terminate().await?;
    let path = s.sandbox.data.join("agent-runtime/btcc.sqlite");
    let db = rusqlite::Connection::open(&path)?;
    for (id, target, proposed, created_at) in [
        ("add-criterion", spec, added_body.as_str(), "2026-01-01"),
        (
            "remove-criterion",
            spec,
            "# Export design\n- EX-01 Open CSV",
            "2026-01-02",
        ),
        ("missing-spec", "missing-spec", body, "2026-01-03"),
    ] {
        let changes = json!([{"op":"spec.edit","id":target,"expected_revision":created["revision"],"body":proposed}]);
        db.execute(
            "INSERT INTO canon_proposals(id,project_id,summary,changes_json,state,created_at,source,actor_json) VALUES(?1,?2,?1,?3,'open',?4,'mcp','{}')",
            rusqlite::params![id, project, changes.to_string(), created_at],
        )?;
    }
    drop(db);
    s.restart().await?;
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let current = call(&s, "canon_get_spec", json!({"spec_id":spec})).await?;
            if current["specs"][0]["body"]
                .as_str()
                .is_some_and(|body| body.contains("EX-03"))
            {
                return Ok::<(), HarnessError>(());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .map_err(|_| butler_e2e::e2e::harness_error("Safe proposal was not applied at startup"))??;
    let db = rusqlite::Connection::open(&path)?;
    for (id, expected) in [
        ("add-criterion", "applied"),
        ("remove-criterion", "cancelled"),
        ("missing-spec", "stale"),
    ] {
        let state: String =
            db.query_row("SELECT state FROM canon_proposals WHERE id=?1", [id], |r| {
                r.get(0)
            })?;
        assert_eq!(state, expected, "{id}");
    }
    let open: i64 = db.query_row(
        "SELECT count(*) FROM canon_proposals WHERE source='mcp' AND state='open'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(open, 0);
    drop(db);
    s.finish().await
}
