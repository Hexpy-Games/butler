//! One device's connection: a cut network (lost calls, nothing queued, the nudge-once reconnect)
//! and sign-out / sign-in.
use super::*;
use crate::idle_resources::writes::quiet_after_settle;

#[tokio::test]
async fn canon_online_03_connection() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let Some(cloud) = Cloud::start().await? else {
        butler_e2e::skip!("BUTLER_E2E_CLOUD_DIR not set")
    };
    let a = device(&cloud, "CANON-ONLINE-03-A", A).await?;
    let b = device(&cloud, "CANON-ONLINE-03-B", B).await?;
    let (ap, bp) = share(&cloud, &a, &b).await;
    network(&cloud, &a, &b, &ap, &bp).await;
    sign_out_and_in(&cloud, &a, &b, &ap, &bp).await;
    a.s.finish().await?;
    b.s.finish().await
}

/// B's network to the cloud is cut. A read and a write fail with `cloud_unavailable`; only a create is sent
/// twice; nothing reaches the server later. When the network returns, B's first answered call nudges the
/// worker out of its 8 s backoff, so it reconnects within 4 s.
async fn network(cloud: &Cloud, a: &Device, b: &Device, ap: &str, bp: &str) {
    let epic = a.create(ap, "epics", json!({"title": "t0"})).await;
    let id = epic.as_str();
    eventually("B has the 과제", move || async move {
        b.epic(id).await.is_some()
    })
    .await;
    let revision = b.epic(&epic).await.unwrap()["revision"].clone();
    cloud.cut(B, true);
    eventually("B is offline", move || async move {
        b.link(bp).await["connection"] == "offline"
    })
    .await;
    let path = format!("/projects/{bp}/canon");
    let calls = cloud.calls(B);
    let read = b.s.gw.get(&path).await.unwrap();
    assert_eq!(
        (read.status, read.error_code()),
        (502, Some("cloud_unavailable")),
        "{}",
        read.text
    );
    assert_eq!(cloud.calls(B), calls + 1, "a lost read is not resent");
    let edit = json!({"title": "lost", "expected_revision": revision});
    let edit =
        b.s.gw
            .patch(&format!("/canon/epics/{epic}"), edit)
            .await
            .unwrap();
    assert_eq!(
        (edit.status, edit.error_code()),
        (502, Some("cloud_unavailable")),
        "{}",
        edit.text
    );
    assert_eq!(cloud.calls(B), calls + 2, "a lost edit is not resent");
    let create =
        b.s.gw
            .post(
                &format!("/projects/{bp}/canon/epics"),
                json!({"title": "lost create"}),
            )
            .await
            .unwrap();
    assert_eq!(
        (create.status, create.error_code()),
        (502, Some("cloud_unavailable")),
        "{}",
        create.text
    );
    assert_eq!(cloud.calls(B), calls + 4, "a lost create is sent once more");
    // Refusals at 1, 3 and 7 s after the cut; the worker then waits 8 s.
    eventually("three refused reconnects", move || async move {
        cloud.refused(B) >= 3
    })
    .await;
    cloud.cut(B, false);
    assert_eq!(b.s.gw.get(&path).await.unwrap().status, 200);
    // Measured from B's first answered call to the first "connected" seen; without the nudge it would take up to 8 s.
    let answered = Instant::now();
    let reconnected = tokio::time::timeout(Duration::from_secs(4), async {
        while b.link(bp).await["connection"] != "connected" {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    assert!(
        reconnected.is_ok(),
        "no reconnect within 4 s of the first answered call"
    );
    butler_e2e::assert_wall_clock_budget!(
        answered.elapsed(),
        Duration::from_secs(4),
        "CANON-ONLINE-03 reconnect after nudge"
    );
    // +4 during the cut (read 1, edit 1, create 2), +1 for the read after it, +2 for the reconcile (`canon`, `tags`; it runs before the worker
    // reports "connected"). A replayed lost write would be one more.
    assert_eq!(cloud.calls(B), calls + 7);
    assert_eq!(a.epic(&epic).await.unwrap()["title"], "t0");
    assert_eq!(
        ids(&board(a, ap).await["backlog"]),
        [epic],
        "the lost create never reached the server"
    );
    assert_eq!(
        cloud.calls(B),
        calls + 7,
        "nothing from B was replayed later"
    );
}

/// Sign-out closes B's socket (no updates can arrive) and B's reads fail as signed out; signing in again
/// reconnects and the reconcile brings the 과제 created meanwhile.
async fn sign_out_and_in(cloud: &Cloud, a: &Device, b: &Device, ap: &str, bp: &str) {
    let attempts = cloud.attempts(B);
    let reply = b
        .app
        .send(Method::DELETE, "/setup/butler-account", None, &[])
        .await
        .unwrap();
    assert_eq!(reply.status, 200, "{}", reply.text);
    eventually("B's socket is closed", move || async move {
        cloud.sockets(B) == 0
    })
    .await;
    // The server closed the socket itself (4006); signed out, B's worker must stay idle: no members read, no upgrade.
    quiet_after_settle(
        &b.s.sandbox.data,
        Some(&b.s.gw),
        &[],
        async || Ok(()),
        Duration::from_secs(2),
    )
    .await
    .unwrap();
    assert_eq!(
        cloud.attempts(B),
        attempts,
        "B tried to reconnect while signed out"
    );
    let read = b.s.gw.get(&format!("/projects/{bp}/canon")).await.unwrap();
    assert_eq!(
        (read.status, read.error_code()),
        (401, Some("butler_account_signed_out")),
        "{}",
        read.text
    );
    let epic = a
        .create(ap, "epics", json!({"title": "while B was out"}))
        .await;
    sign_in(&b.app, B).await.unwrap();
    let id = epic.as_str();
    eventually("B has it after signing in", move || async move {
        b.epic(id).await.is_some()
    })
    .await;
}
