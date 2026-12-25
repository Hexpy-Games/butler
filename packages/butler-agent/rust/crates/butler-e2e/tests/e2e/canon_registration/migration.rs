use super::*;

#[tokio::test]
async fn pre_existing_bindings_keep_their_home_chats_after_migration() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut s, _, server, project, _) = setup("CP-home-migration", Access::AskAlways).await?;
    let chat = data(
        s.gw.post(
            "/sessions",
            json!({"title":"기존 프로젝트 대화","kind":"project","project_id":project}),
        )
        .await?,
        201,
    )["session"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut epics = Vec::new();
    for title in ["기존 과제 하나", "기존 과제 둘"] {
        let epic = data(
            s.gw.post(
                &format!("/projects/{project}/canon/epics"),
                json!({"title":title}),
            )
            .await?,
            201,
        );
        let id = epic["id"].as_str().unwrap().to_owned();
        let linked = data(
            s.gw.post(
                &format!("/canon/epics/{id}/conversation"),
                json!({"session_id":chat}),
            )
            .await?,
            200,
        );
        assert_eq!(linked["work"]["home_session_id"], chat);
        epics.push(id);
    }
    s.agent.terminate().await?;
    let db = butler_platform::sqlite::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    db.execute_batch("ALTER TABLE canon_session_epics DROP COLUMN is_home")?;
    drop(db);
    s.gw = s.agent.start_again().await?;
    for id in &epics {
        let epic = data(s.gw.get(&format!("/canon/epics/{id}")).await?, 200);
        assert_eq!(epic["home_session_id"], chat);
        assert_eq!(epic["sessions"][0]["is_home"], 1);
    }
    server.abort();
    s.finish().await
}

#[tokio::test]
async fn existing_epics_are_numbered_once_in_creation_order() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut s, _, server, project, _) = setup("CP-number-migration", Access::AskAlways).await?;
    let path = format!("/projects/{project}/canon/epics");
    let mut epics = Vec::new();
    for title in ["첫 과제", "둘째 과제", "셋째 과제"] {
        let epic = data(s.gw.post(&path, json!({"title":title})).await?, 201);
        epics.push(epic["id"].as_str().unwrap().to_owned());
    }
    s.agent.terminate().await?;
    let database = s.sandbox.data.join("agent-runtime/btcc.sqlite");
    let db = butler_platform::sqlite::open(&database)?;
    db.execute_batch(
        "DROP INDEX canon_epics_number;
        DROP INDEX canon_epics_unnumbered;
        ALTER TABLE canon_epics DROP COLUMN number;
        ALTER TABLE canon_epics DROP COLUMN priority;
        DROP TABLE canon_priorities;
        DELETE FROM canon_counters WHERE key='epic_number';
        INSERT INTO canon_space_links(project_id,space_id,account_id,role,state,linked_at) VALUES('shared-project','shared-space','account','owner','linked',1);
        INSERT INTO canon_epics(id,project_id,title,origin,created_at,updated_at,created_by) VALUES('wk_placeholder','shared-project','','board',0,0,'{}');",
    )?;
    for (id, created_at) in epics.iter().zip([2, 3, 1]) {
        db.execute(
            "UPDATE canon_epics SET created_at=?2 WHERE id=?1",
            rusqlite::params![id, created_at],
        )?;
    }
    drop(db);
    s.gw = s.agent.start_again().await?;
    for (id, number) in epics.iter().zip([2, 3, 1]) {
        let epic = data(s.gw.get(&format!("/canon/epics/{id}")).await?, 200);
        assert_eq!(epic["number"], number);
    }
    let first = format!("/canon/epics/{}", epics[0]);
    let epic = data(s.gw.get(&first).await?, 200);
    assert_eq!(epic.get("priority"), Some(&Value::Null));
    let ranked = data(
        s.gw.patch(
            &first,
            json!({"expected_revision":epic["revision"],"priority":0}),
        )
        .await?,
        200,
    );
    assert_eq!(ranked["priority"], 0);
    s.agent.terminate().await?;
    let db = butler_platform::sqlite::open(&database)?;
    let placeholder: Option<i64> = db.query_row(
        "SELECT number FROM canon_epics WHERE id='wk_placeholder'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(placeholder, None);
    drop(db);
    s.gw = s.agent.start_again().await?;
    for (id, number) in epics.iter().zip([2, 3, 1]) {
        let epic = data(s.gw.get(&format!("/canon/epics/{id}")).await?, 200);
        assert_eq!(epic["number"], number);
    }
    let next = data(s.gw.post(&path, json!({"title":"넷째 과제"})).await?, 201);
    assert_eq!(next["number"], 4);
    server.abort();
    s.finish().await
}
