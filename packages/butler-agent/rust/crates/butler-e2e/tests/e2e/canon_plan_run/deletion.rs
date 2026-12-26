use super::*;
use crate::purged::purged;
use crate::session_delete_cleanup::purge::support::{APP, BTCC, open, scalar, strings};
#[tokio::test]
async fn session_delete_removes_queue_and_bindings() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server, first, chat) =
        crate::canon_link::setup("CB-DELETE", false, false).await?;
    script.release();
    let started = s.gw.say(&chat, "Process the release epic").await?;
    s.gw.wait_terminal(
        &chat,
        &s.gw.accepted_turn(&started).await?,
        std::time::Duration::from_secs(60),
    )
    .await?;
    crate::canon_link::wait_label(&s, &first, "in_review").await?;
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let links: i64 = db.query_row("SELECT count(*) FROM canon_epic_work_links", [], |r| {
        r.get(0)
    })?;
    assert_eq!(links, 1);
    drop(db);
    script
        .quick
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let (plan, _) = plan(&s, &script, &first).await?;
    data(
        s.gw.post(
            &format!("/sessions/{chat}/canon/queue"),
            json!({"op":"plan_run","plan_id":plan}),
        )
        .await?,
        200,
    );
    data(
        s.gw.patch(&format!("/sessions/{chat}"), json!({"archived":true}))
            .await?,
        200,
    );
    let view = data(
        s.gw.get(&format!("/sessions/{chat}/canon/queue")).await?,
        200,
    );
    assert_eq!(
        view["chains"].as_array().unwrap().len(),
        1,
        "archive retains queue"
    );
    let other = data(
        s.gw.post("/sessions", json!({"title":"Other","kind":"chat"}))
            .await?,
        201,
    );
    let other = other["session"]["id"].as_str().unwrap();
    let offer = uuid::Uuid::new_v4().to_string();
    let app = rusqlite::Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
    app.execute_batch("CREATE TRIGGER reject_offer BEFORE INSERT ON app_initiated_messages WHEN NEW.kind='canon_take_here' BEGIN SELECT RAISE(ABORT,'projection unavailable'); END;")?;
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    db.execute("INSERT INTO canon_intents(op_id,kind,payload_json,state,revision,created_at) VALUES(?1,'canon_take_here',?2,'pending',1,0)", rusqlite::params![offer,json!({"session_id":butler_gateway::gateway::app_session_hint(other),"other_session_id":butler_gateway::gateway::app_session_hint(&chat),"epic_id":first,"epic_title":"Release","state":"pending"}).to_string()])?;
    data(
        s.gw.delete(&format!("/sessions/{chat}?permanent=true"))
            .await?,
        200,
    );
    app.execute_batch("DROP TRIGGER reject_offer")?;
    assert_eq!(
        db.query_row::<String, _, _>(
            "SELECT state FROM canon_intents WHERE op_id=?1",
            [&offer],
            |r| r.get(0)
        )?,
        "applied"
    );
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    assert_eq!(
        db.query_row::<i64, _, _>("SELECT count(*) FROM canon_epic_work_links", [], |r| r
            .get(0))?,
        links
    );
    for table in ["canon_session_queue", "canon_session_epics"] {
        assert_eq!(
            db.query_row::<i64, _, _>(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?,
            0
        );
    }
    assert_eq!(
        db.query_row::<i64, _, _>(
            "SELECT count(*) FROM canon_intents WHERE op_id=?1 AND state='applied'",
            [format!("session-delete:{chat}")],
            |r| r.get(0)
        )?,
        1
    );
    drop(db);
    s.finish().await?;
    server.abort();
    Ok(())
}
/// The rows of one Work that a purge of its chat has to keep.
fn kept_records(db: &rusqlite::Connection, work: &str) -> Result<Vec<String>, HarnessError> {
    let mut kept = Vec::new();
    for table in [
        "btcc_guided_works",
        "btcc_guided_work_plan_revisions",
        "btcc_guided_work_checkpoint_revisions",
        "btcc_guided_work_review_revisions",
        "btcc_guided_work_disposition_revisions",
    ] {
        let mut query = db.prepare(&format!(
            "SELECT * FROM {table} WHERE work_id=?1 ORDER BY rowid"
        ))?;
        let columns = query.column_count();
        let mut rows = query.query([work])?;
        while let Some(row) = rows.next()? {
            let values: Vec<rusqlite::types::Value> = (0..columns)
                .map(|i| row.get(i))
                .collect::<rusqlite::Result<_>>()?;
            kept.push(format!("{table} {values:?}"));
        }
    }
    Ok(kept)
}

/// The epic as the App shows it: status, task counts and progress.
async fn shown(s: &butler_e2e::e2e::scenario::Scenario, id: &str) -> Result<String, HarnessError> {
    let epic = data(s.gw.get(&format!("/canon/epics/{id}")).await?, 200);
    let progress = data(s.gw.get(&format!("/canon/epics/{id}/progress")).await?, 200);
    Ok(json!([epic["canon_status"], epic["task_counts"], progress]).to_string())
}

#[tokio::test]
async fn purge_keeps_linked_work_and_links_later_plans() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server, first, chat) =
        crate::canon_link::setup("CB-PURGE-LINK", false, false).await?;
    script.release();
    let started = s.gw.say(&chat, "Process the release epic").await?;
    s.gw.wait_terminal(
        &chat,
        &s.gw.accepted_turn(&started).await?,
        std::time::Duration::from_secs(60),
    )
    .await?;
    crate::canon_link::wait_label(&s, &first, "in_review").await?;
    let btcc = open(&s, BTCC)?;
    let work: String =
        btcc.query_row("SELECT btcc_work_id FROM canon_epic_work_links", [], |r| {
            r.get(0)
        })?;
    let hint: String = open(&s, APP)?.query_row(
        "SELECT COALESCE(runtime_session_hint,'butler/app-'||id) FROM chats WHERE id=?1",
        [&chat],
        |r| r.get(0),
    )?;
    let turns = json!(strings(
        &btcc,
        "SELECT turn_id FROM btcc_turns WHERE session_id=?1",
        &hint
    )?)
    .to_string();
    let calls = "SELECT count(*) FROM btcc_guided_tool_calls \
                 WHERE turn_id IN (SELECT value FROM json_each(?1))";
    // Plan, checkpoint, review and disposition calls are the Work's records.
    let record_calls = "SELECT count(*) FROM btcc_guided_tool_calls \
                        WHERE turn_id IN (SELECT value FROM json_each(?1)) \
                        AND status='completed' AND tool_name IN ('replace_work_plan',\
                        'record_work_checkpoint','record_work_review','record_work_disposition')";
    let recorded = scalar(&btcc, record_calls, &turns)?;
    assert!(recorded > 0);
    assert!(scalar(&btcc, calls, &turns)? > recorded);
    let records = kept_records(&btcc, &work)?;
    for table in ["plan", "checkpoint", "review"] {
        let name = format!("btcc_guided_work_{table}_revisions ");
        eprintln!(
            "linked work {table} revisions: {}",
            records.iter().filter(|row| row.starts_with(&name)).count()
        );
    }
    let view = shown(&s, &first).await?;

    data(
        s.gw.delete(&format!("/sessions/{chat}?permanent=true"))
            .await?,
        200,
    );
    purged(&s, &chat).await?;
    assert_eq!(scalar(&btcc, record_calls, &turns)?, recorded);
    assert_eq!(scalar(&btcc, calls, &turns)?, recorded);
    assert_eq!(kept_records(&btcc, &work)?, records);
    let purged_view = shown(&s, &first).await?;

    // Rowids of the removed calls are used again; the link cursor must not skip them.
    let second = {
        let mut epics = script.epics.lock().unwrap();
        epics.swap(0, 1);
        epics[0].clone()
    };
    let other = data(
        s.gw.post(&format!("/canon/epics/{second}/conversation"), json!({}))
            .await?,
        200,
    )["session_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let started = s.gw.say(&other, "Process the documentation epic").await?;
    s.gw.wait_terminal(
        &other,
        &s.gw.accepted_turn(&started).await?,
        std::time::Duration::from_secs(60),
    )
    .await?;
    crate::canon_link::wait_label(&s, &second, "in_review").await?;
    assert_eq!(
        scalar(
            &btcc,
            "SELECT count(*) FROM canon_epic_work_links WHERE btcc_work_id<>?1",
            &work
        )?,
        1
    );
    // Compared last so that the link check above runs either way.
    assert_eq!(purged_view, view);
    s.finish().await?;
    server.abort();
    Ok(())
}
mod requires_e2e_fixtures {
    use super::*;
    #[tokio::test]
    async fn session_delete_orphan_reconcile() -> Result<(), HarnessError> {
        butler_e2e::gate!();
        let (mut s, script, server, first, chat) =
            crate::canon_link::setup("CB-ORPHAN", false, false).await?;
        script
            .quick
            .store(true, std::sync::atomic::Ordering::SeqCst);
        data(
            s.gw.post(
                &format!("/sessions/{chat}/canon/queue"),
                json!({"op":"start_now","epic_id":first}),
            )
            .await?,
            200,
        );
        s.agent.terminate().await?;
        let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
        // The HTTP hold does not park background outbox replay. Keep every
        // Canon delete before its commit until we have injected the crash.
        db.execute_batch("CREATE TRIGGER refuse_delete BEFORE DELETE ON canon_session_epics BEGIN SELECT RAISE(ABORT,'crash boundary'); END;")?;
        let release = s.sandbox.data.join("delete-release");
        s.agent
            .launch
            .set_env("BUTLER_E2E_HOLD_POINT", "canon_session_delete");
        s.agent
            .launch
            .set_env("BUTLER_E2E_HOLD_RELEASE", release.to_string_lossy());
        s.gw = s.agent.start_again().await?;
        let gw = s.gw.clone();
        let target = chat.clone();
        let deleting = tokio::spawn(async move {
            gw.delete(&format!("/sessions/{target}?permanent=true"))
                .await
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !release.with_extension("held").exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "delete commit barrier was not reached"
            );
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert!(
            db.query_row::<i64, _, _>("SELECT count(*) FROM canon_session_epics", [], |r| r
                .get(0))?
                > 0
        );
        let app =
            rusqlite::Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
        assert_eq!(
            app.query_row::<i64, _, _>("SELECT count(*) FROM chats WHERE id=?1", [&chat], |r| r
                .get(0))?,
            0,
            "App deletion must be committed before the crash"
        );
        assert_eq!(
            app.query_row::<i64, _, _>(
                "SELECT count(*) FROM app_canon_session_deletes WHERE op_id=?1",
                [format!("session-delete:{chat}")],
                |r| r.get(0)
            )?,
            1,
            "Canon deletion must remain pending before the crash"
        );
        drop(app);
        s.agent.kill9()?;
        let _ = deleting.await;
        db.execute_batch("DROP TRIGGER refuse_delete")?;
        std::fs::write(&release, b"continue")?;
        s.gw = s.agent.start_again().await?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            if db.query_row::<i64, _, _>("SELECT count(*) FROM canon_session_epics", [], |r| {
                r.get(0)
            })? == 0
            {
                break;
            }
            assert!(std::time::Instant::now() < deadline);
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert_eq!(
            db.query_row::<i64, _, _>("SELECT count(*) FROM canon_session_queue", [], |r| r
                .get(0))?,
            0
        );
        drop(db);
        drop(script);
        s.finish().await?;
        server.abort();
        Ok(())
    }
}
