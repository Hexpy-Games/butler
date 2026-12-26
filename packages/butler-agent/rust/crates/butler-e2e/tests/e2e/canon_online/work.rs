//! Shared work on one online project: roles, plan and backlog order, and a remote delete of a
//! 과제 the other device is running.
use super::*;
use crate::canon_link::stub::Script;
use std::sync::atomic::Ordering;

#[tokio::test]
async fn canon_online_02_shared_work() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let Some(cloud) = Cloud::start().await? else {
        butler_e2e::skip!("BUTLER_E2E_CLOUD_DIR not set")
    };
    let (model, script, _server) = crate::canon_link::stub::start(false, false).await?;
    let a = device(&cloud, "CANON-ONLINE-02-A", A).await?;
    let b = device_with(&cloud, "CANON-ONLINE-02-B", B, Some(&model)).await?;
    let (ap, bp) = share(&cloud, &a, &b).await;
    let first = roles(&a, &b, &ap, &bp).await;
    order(&a, &b, &ap, &bp, &first).await;
    running_delete(&a, &b, &ap, &script).await;
    a.s.finish().await?;
    b.s.finish().await
}

/// B demoted to viewer is refused; promoted back, B edits again. Returns the 과제 (in the backlog).
async fn roles(a: &Device, b: &Device, ap: &str, bp: &str) -> String {
    let epic = a.create(ap, "epics", json!({"title": "t0"})).await;
    let id = epic.as_str();
    eventually("B has the 과제", move || async move {
        b.epic(id).await.is_some()
    })
    .await;
    for (role, status) in [("viewer", 403), ("editor", 200)] {
        let account = member(a, ap, B).await;
        a.online(
            json!({"action": "set_role", "project_id": ap, "account_id": account, "role": role}),
        )
        .await;
        eventually("B's link has the new role", move || async move {
            let link = b.link(bp).await;
            link["role"] == role && link["connection"] == "connected"
        })
        .await;
        let expected = b.epic(&epic).await.unwrap()["revision"].clone();
        let body = json!({"title": format!("by B as {role}"), "expected_revision": expected});
        let reply =
            b.s.gw
                .patch(&format!("/canon/epics/{epic}"), body)
                .await
                .unwrap();
        assert_eq!(reply.status, status, "{}", reply.text);
        let expected = if role == "viewer" {
            "t0".to_owned()
        } else {
            format!("by B as {role}")
        };
        if role == "viewer" {
            assert_eq!(reply.error_code(), Some("permission"));
        }
        assert_eq!(
            a.epic(&epic).await.unwrap()["title"],
            expected.as_str(),
            "the server holds exactly B's allowed write"
        );
    }
    let expected = a.epic(&epic).await.unwrap()["revision"].clone();
    let body = json!({"branches": ["main"], "expected_revision": expected});
    let reply =
        a.s.gw
            .patch(&format!("/canon/epics/{epic}"), body)
            .await
            .unwrap();
    assert_eq!(reply.status, 400, "{}", reply.text);
    assert_eq!(reply.error_code(), Some("canon_online_unsupported"));
    epic
}

/// Order from both devices: A reorders the plan, B sees it; B's reorder from the old plan
/// revision is refused; B moves cards between backlog and plan, A sees it.
async fn order(a: &Device, b: &Device, ap: &str, bp: &str, backlog: &str) {
    let plan = a
        .call(
            Method::POST,
            &format!("/projects/{ap}/canon/plans"),
            json!({"title": "P"}),
            201,
        )
        .await;
    let plan = plan["id"].as_str().unwrap().to_owned();
    let first = a
        .create(ap, "epics", json!({"title": "e1", "plan_id": plan}))
        .await;
    let second = a
        .create(ap, "epics", json!({"title": "e2", "plan_id": plan}))
        .await;
    let seen = board(b, bp).await;
    assert_eq!(
        ids(&seen["plans"][0]["works"]),
        [first.clone(), second.clone()]
    );
    assert_eq!(ids(&seen["backlog"]), [backlog.to_owned()]);
    let stale = seen["plans"][0]["revision"].clone();
    let path = format!("/canon/plans/{plan}/order");
    let reordered = a
        .call(
            Method::POST,
            &path,
            json!({"work_ids": [second, first], "expected_revision": stale}),
            200,
        )
        .await;
    assert_eq!(
        ids(&board(b, bp).await["plans"][0]["works"]),
        [second.clone(), first.clone()]
    );
    let reply =
        b.s.gw
            .post(
                &path,
                json!({"work_ids": [first, second], "expected_revision": stale}),
            )
            .await
            .unwrap();
    assert_eq!(reply.status, 409, "{}", reply.text);
    assert_eq!(reply.error_code(), Some("conflict"));
    assert_eq!(
        reply.body["error"]["current"]["revision"],
        reordered["revision"]
    );
    // The refused reorder changed nothing.
    assert_eq!(
        ids(&board(a, ap).await["plans"][0]["works"]),
        [second.clone(), first.clone()]
    );
    move_to(b, backlog, json!({"plan_id": plan, "before_id": first})).await;
    // Placed before `first`, not appended.
    assert_eq!(
        ids(&board(a, ap).await["plans"][0]["works"]),
        [second.clone(), backlog.to_owned(), first.clone()]
    );
    move_to(b, &first, json!({"plan_id": null})).await;
    let seen = board(a, ap).await;
    assert_eq!(
        ids(&seen["plans"][0]["works"]),
        [second, backlog.to_owned()]
    );
    assert_eq!(ids(&seen["backlog"]), [first]);
}

/// `PATCH /canon/epics/{epic}` on `device` with `body` and the current revision.
async fn move_to(device: &Device, epic: &str, mut body: Value) {
    body["expected_revision"] = device.epic(epic).await.unwrap()["revision"].clone();
    let reply = device
        .s
        .gw
        .patch(&format!("/canon/epics/{epic}"), body)
        .await
        .unwrap();
    assert_eq!(reply.status, 200, "{}", reply.text);
}

/// B runs a chain: E1 running (its step turn held at the stub model) and E2 waiting. A deletes E1.
/// The PRODUCT cancels E1's turn (the test never releases it); E1's queue row and session link go;
/// E2's turn starts only after E1's turn ended, and B's session never has two live turns.
async fn running_delete(a: &Device, b: &Device, ap: &str, script: &Script) {
    let first = a.create(ap, "epics", json!({"title": "Run me"})).await;
    let second = a.create(ap, "epics", json!({"title": "Then me"})).await;
    let pair = (first.as_str(), second.as_str());
    eventually("B has both 과제", move || async move {
        b.epic(pair.0).await.is_some() && b.epic(pair.1).await.is_some()
    })
    .await;
    let opened = b
        .call(
            Method::POST,
            &format!("/canon/epics/{first}/conversation"),
            json!({}),
            200,
        )
        .await;
    let chat = opened["session_id"].as_str().unwrap().to_owned();
    b.call(
        Method::POST,
        &format!("/canon/epics/{second}/conversation"),
        json!({"session_id": chat}),
        200,
    )
    .await;
    script.quick.store(true, Ordering::SeqCst);
    script.hold_report.store(true, Ordering::SeqCst);
    let queue = format!("/sessions/{chat}/canon/queue");
    b.call(
        Method::POST,
        &queue,
        json!({"op": "start_now", "epic_id": first}),
        200,
    )
    .await;
    script.wait_reporting().await;
    b.call(
        Method::POST,
        &queue,
        json!({"op": "after", "epic_id": second, "target_epic_id": first}),
        200,
    )
    .await;
    let db =
        rusqlite::Connection::open(b.s.sandbox.data.join("agent-runtime/btcc.sqlite")).unwrap();
    let app = rusqlite::Connection::open(b.s.sandbox.data.join("app-server/butler-client.sqlite"))
        .unwrap();
    let one = |sql: &str, key: &str| db.query_row(sql, [key], |r| r.get::<_, i64>(0)).unwrap();
    let running = "SELECT count(*) FROM canon_session_queue WHERE epic_id=?1 AND state='running'";
    let waiting = "SELECT count(*) FROM canon_session_queue WHERE epic_id=?1 AND state='waiting'";
    let linked = "SELECT (SELECT count(*) FROM canon_session_queue WHERE epic_id=?1)+(SELECT count(*) FROM canon_session_epics WHERE epic_id=?1)";
    assert_eq!(
        (
            one(running, &first),
            one(waiting, &second),
            one(linked, &first)
        ),
        (1, 1, 2)
    );
    // A step's op id: its queue row's `step_op_id`, which is also its step message's `source_key` (App DB).
    let op = |epic: &str| {
        let sql = "SELECT step_op_id FROM canon_session_queue WHERE epic_id=?1 AND step_op_id IS NOT NULL";
        db.query_row(sql, [epic], |r| r.get::<_, String>(0)).ok()
    };
    let first_op = op(&first).unwrap();
    // Both steps' turns in ONE read: (op, turn id, turn state) per step message, turn columns NULL before the turn exists.
    let turns = |second_op: &str| -> Vec<(String, Option<String>, Option<String>)> {
        let sql = "SELECT i.source_key, t.id, t.state FROM app_initiated_messages i LEFT JOIN turns t ON t.user_message_id=i.message_id WHERE i.source_key IN (?1, ?2)";
        let mut statement = app.prepare(sql).unwrap();
        let rows = statement.query_map([first_op.as_str(), second_op], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        });
        rows.unwrap().collect::<rusqlite::Result<_>>().unwrap()
    };
    // E1's turn, captured while its step runs.
    let first_turn = turns("")
        .into_iter()
        .find_map(|(source, id, _)| (source == first_op).then_some(id).flatten())
        .unwrap();
    let session: String = db
        .query_row("SELECT session_id FROM btcc_turns WHERE semantic_state IN ('admitted','delivery_committed')", [], |r| r.get(0))
        .unwrap();
    let live = "SELECT count(*) FROM btcc_turns WHERE session_id=?1 AND semantic_state IN ('admitted','delivery_committed')";
    assert_eq!(one(live, &session), 1);
    const TERMINAL: [&str; 4] = ["delivered", "cancelled", "failed", "runtime_fault"];
    // One poll: (E1's turn state, E2's own step turn state if that turn exists). Turn states come from one read;
    // E2's turn is identified through E2's queue row op id, so no other turn can satisfy it.
    let sample = || {
        let second_op = op(&second).unwrap_or_default();
        let rows = turns(&second_op);
        let first_state = rows
            .iter()
            .find(|(_, id, _)| id.as_deref() == Some(first_turn.as_str()))
            .and_then(|(.., state)| state.clone())
            .unwrap();
        let second_state = rows
            .iter()
            .find(|(source, id, _)| !second_op.is_empty() && *source == second_op && id.is_some())
            .and_then(|(.., state)| state.clone());
        let first_live = !TERMINAL.contains(&first_state.as_str());
        let second_live = second_state
            .as_deref()
            .is_some_and(|state| !TERMINAL.contains(&state));
        assert!(
            !(first_live && second_live),
            "E2's turn is live while E1's turn is live"
        );
        assert!(one(live, &session) <= 1, "two live turns in B's session");
        assert!(
            first_live || first_state == "cancelled",
            "E1's turn ended as {first_state}, not cancelled"
        );
        (first_state, second_state)
    };
    let sample = &sample;
    let revision = a.epic(&first).await.unwrap()["revision"].clone();
    a.call(
        Method::DELETE,
        &format!("/canon/epics/{first}"),
        json!({"expected_revision": revision}),
        200,
    )
    .await;
    within(
        "the product cancelled E1's turn",
        Duration::from_secs(30),
        move || async move { sample().0 == "cancelled" },
    )
    .await;
    assert_eq!(
        one(linked, &first),
        0,
        "E1's queue row and session link are gone"
    );
    assert!(
        b.gone(&first).await,
        "E1 answers 404 work_model_not_found on B"
    );
    within(
        "E2's own step turn started",
        Duration::from_secs(30),
        move || async move { sample().1.is_some() },
    )
    .await;
    let first_id = first.as_str();
    within(
        "E1's cancellation row is cleared when its turn ends",
        Duration::from_secs(10),
        move || async move {
            one(
                "SELECT count(*) FROM canon_step_cancellations WHERE epic_id=?1",
                first_id,
            ) == 0
        },
    )
    .await;
    // Retry bound: a failing reconcile retries at most once per second, so it logs a few lines at most, never a storm.
    let warnings: usize = std::fs::read_dir(b.s.sandbox.data.join("logs/agent/main"))
        .unwrap()
        .filter_map(|entry| std::fs::read_to_string(entry.unwrap().path()).ok())
        .map(|log| {
            log.matches("Canon source cancellation remains pending")
                .count()
        })
        .sum();
    assert!(warnings <= 5, "{warnings} pending-cancellation warnings");
    // Cleanup only: the stub's handler for E1's cancelled request is still waiting.
    script.finish_report();
    drop(db);
}
