use super::*;
use rusqlite::{Connection, params};

#[tokio::test]
async fn canon_online_07_account_switch() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let Some(cloud) = Cloud::start().await? else {
        butler_e2e::skip!("BUTLER_E2E_CLOUD_DIR not set")
    };
    let a = device(&cloud, "CANON-ONLINE-07-A", A).await?;
    let b = device(&cloud, "CANON-ONLINE-07-B", B).await?;
    let (ap, bp) = share(&cloud, &a, &b).await;
    let y = b.create(&bp, "epics", json!({"title": "y"})).await;
    let (on_b, id, bp_ref) = (&b, y.as_str(), bp.as_str());
    eventually("B has the 과제", move || async move {
        on_b.epic(id).await.is_some()
    })
    .await;

    let reply = b
        .app
        .send(Method::DELETE, "/setup/butler-account", None, &[])
        .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    sign_in(&b.app, A).await?;
    let reply = b.s.gw.get(&format!("/projects/{bp}/canon")).await?;
    assert_eq!(
        (reply.status, reply.error_code()),
        (409, Some("canon_online_account_mismatch")),
        "{}",
        reply.text
    );
    let db = Connection::open(b.s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let placeholder = "SELECT count(*) FROM canon_epics WHERE id=?1";
    assert_eq!(db.query_row(placeholder, [&y], |r| r.get::<_, i64>(0))?, 1);

    let account = member(&a, &ap, B).await;
    a.online(json!({"action": "remove_member", "project_id": ap, "account_id": account}))
        .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(db.query_row(placeholder, [&y], |r| r.get::<_, i64>(0))?, 1);

    let reply = b
        .app
        .send(Method::DELETE, "/setup/butler-account", None, &[])
        .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    sign_in(&b.app, B).await?;
    eventually("B's link is detached and the 과제 is gone", move || async move {
        on_b.link(bp_ref).await["state"] == "detached" && on_b.gone(id).await
    })
    .await;
    assert_eq!(
        db.query_row("SELECT count(*) FROM canon_retained", [], |r| r
            .get::<_, i64>(0))?,
        0
    );
    drop(db);
    a.s.finish().await?;
    b.s.finish().await
}

#[tokio::test]
async fn canon_online_08_uploader_keeps_originals() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let Some(cloud) = Cloud::start().await? else {
        butler_e2e::skip!("BUTLER_E2E_CLOUD_DIR not set")
    };
    let mut a = device(&cloud, "CANON-ONLINE-08-A", A).await?;
    let ap = a.project("Team").await;
    a.online(json!({"action": "link", "project_id": ap, "name": "Team"}))
        .await;
    let plan_id = a.create(&ap, "plans", json!({"title": "p"})).await;
    let x = a
        .create(&ap, "epics", json!({"title": "x", "plan_id": plan_id}))
        .await;
    a.call(
        Method::POST,
        &format!("/canon/epics/{x}/conversation"),
        json!({}),
        200,
    )
    .await;

    let reply =
        a.s.gw
            .upload_file(
                &format!("/projects/{ap}/canon/files"),
                "f.txt",
                "text/plain",
                b"hello",
            )
            .await?;
    assert_eq!(reply.status, 201, "{}", reply.text);
    let f = reply.body["data"]["file"]["file_id"].as_str().unwrap();
    let data = &a.s.sandbox.data;
    let app_path = data.join("app-server/butler-client.sqlite");
    let btcc_path = data.join("agent-runtime/btcc.sqlite");
    let file_path = data
        .join(butler_platform::data_paths::MESSAGE_FILES)
        .join(f);
    assert_eq!(
        Connection::open(&app_path)?.execute(
            "INSERT INTO app_canon_epic_files(epic_id,file_id) VALUES(?1,?2)",
            params![x, f],
        )?,
        1
    );
    let db = Connection::open(&btcc_path)?;
    assert_eq!(
        db.execute(
            "UPDATE canon_space_links SET import_id='imp_test' WHERE project_id=?1",
            [&ap]
        )?,
        1
    );
    assert_eq!(
        db.execute(
            "UPDATE canon_epics SET kind='feature', created_by='{\"t\":1}' WHERE id=?1",
            [&x]
        )?,
        1
    );
    assert_eq!(
        a.online(json!({"action": "unlink", "project_id": ap}))
            .await,
        json!({"unlinked": true})
    );

    let empty = board(&a, &ap).await;
    assert_eq!(empty["plans"], json!([]));
    assert_eq!(empty["backlog"], json!([]));
    for (table, field, id) in [
        ("canon_epics", "project_id", &ap),
        ("canon_plans", "project_id", &ap),
        ("canon_tags", "project_id", &ap),
        ("canon_session_epics", "epic_id", &x),
        ("canon_space_links", "project_id", &ap),
    ] {
        let sql = format!("SELECT count(*) FROM {table} WHERE {field}=?1");
        assert_eq!(
            db.query_row(&sql, [id], |r| r.get::<_, i64>(0))?,
            0,
            "{table}"
        );
    }
    drop(db);
    let reply = a.s.gw.get(&format!("/canon/epics/{x}")).await?;
    assert!(reply.status == 404 && reply.error_code() == Some("work_model_not_found"));

    for after_restart in [false, true] {
        if after_restart {
            a.s.restart().await?;
            a.app = AdminClient::new(a.s.gw.clone(), a.s.agent.launch.admin_credential().unwrap());
            let q = a.project("q").await;
            let reply =
                a.s.gw
                    .upload_file(
                        &format!("/projects/{q}/canon/files"),
                        "f.txt",
                        "text/plain",
                        b"hello",
                    )
                    .await?;
            assert_eq!(reply.status, 201, "{}", reply.text);
        }
        let db = Connection::open(&btcc_path)?;
        let mut stmt = db.prepare(
            "SELECT kind, count(*) FROM canon_retained WHERE project_id=?1 GROUP BY kind",
        )?;
        let groups = stmt
            .query_map([&ap], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
            .collect::<rusqlite::Result<std::collections::BTreeMap<_, _>>>()?;
        assert_eq!(
            groups,
            [
                ("epic".to_owned(), 1),
                ("plan".to_owned(), 1),
                ("session_link".to_owned(), 1)
            ]
            .into()
        );
        let epic = db.query_row(
            "SELECT json_extract(row,'$.id'), json_extract(row,'$.kind'), json_extract(row,'$.created_by'),
                    json_extract(row,'$.plan_id'), import_id FROM canon_retained WHERE project_id=?1 AND kind='epic'",
            [&ap],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<String>>(3)?, r.get::<_, String>(4)?)),
        )?;
        assert_eq!(
            epic,
            (
                x.clone(),
                "feature".to_owned(),
                "{\"t\":1}".to_owned(),
                None,
                "imp_test".to_owned()
            )
        );
        let app = Connection::open(&app_path)?;
        assert_eq!(
            app.query_row(
                "SELECT count(*) FROM app_canon_epic_files WHERE epic_id=?1 AND file_id=?2",
                params![x, f],
                |r| r.get::<_, i64>(0),
            )?,
            1
        );
        assert_eq!(
            app.query_row("SELECT count(*) FROM message_files WHERE id=?1", [f], |r| r
                .get::<_, i64>(0),)?,
            1
        );
        assert_eq!(std::fs::read(&file_path)?, b"hello");
    }
    a.s.finish().await
}
