//! Canon online: two devices share one project; Canon goes straight to the (stub) cloud API.
#![allow(clippy::unwrap_used, clippy::panic, reason = "test assertions")]

use std::time::{Duration, Instant};

use butler_e2e::e2e::{
    HarnessError, fake_butler_cloud::FakeButlerCloud, scenario::Scenario, scenario::Setup,
    security::AdminClient,
};
use reqwest::Method;
use serde_json::{Value, json};

const A: &str = "a@example.com";
const B: &str = "b@example.com";

struct Device {
    s: Scenario,
    app: AdminClient,
}

/// A Setup with the Butler account on, signed in as `email`.
async fn device(fake: &FakeButlerCloud, name: &str, email: &str) -> Result<Device, HarnessError> {
    let setup = Setup::new(name)?.env("BUTLER_CLOUD_API_URL", &fake.url);
    std::fs::create_dir_all(setup.sandbox.data.join("gateways"))?;
    std::fs::write(
        setup.sandbox.data.join("gateways/app.json"),
        json!({"config": {"butlerAccountEnabled": true}}).to_string(),
    )?;
    let s = setup.start().await?;
    let app = AdminClient::new(s.gw.clone(), s.agent.launch.admin_credential().unwrap());
    sign_in(&app, email).await?;
    Ok(Device { s, app })
}

async fn sign_in(app: &AdminClient, email: &str) -> Result<(), HarnessError> {
    for body in [
        json!({"action": "start", "email": email}),
        json!({"action": "verify", "email": email, "code": "123456"}),
    ] {
        let reply = app
            .send(Method::POST, "/setup/butler-account", Some(body), &[])
            .await?;
        assert_eq!(reply.status, 200, "{}", reply.text);
    }
    Ok(())
}
impl Device {
    async fn call(&self, method: Method, path: &str, body: Value, status: u16) -> Value {
        let body = (method != Method::GET).then(|| body.to_string());
        let reply = self.s.gw.send(method, path, body).await.unwrap();
        assert_eq!(reply.status, status, "{path}: {}", reply.text);
        reply.body["data"].clone()
    }
    async fn online(&self, body: Value) -> Value {
        let reply = self
            .app
            .send(Method::POST, "/setup/canon-online", Some(body), &[])
            .await
            .unwrap();
        assert_eq!(reply.status, 200, "{}", reply.text);
        reply.body["data"].clone()
    }
    async fn link(&self, project: &str) -> Value {
        let reply = self
            .app
            .send(Method::GET, "/setup/canon-online", None, &[])
            .await
            .unwrap();
        let links = reply.body["data"]["links"].as_array().unwrap().clone();
        links
            .into_iter()
            .find(|link| link["project_id"] == project)
            .unwrap()
    }
    async fn project(&self, name: &str) -> String {
        let body = json!({"source": "scratch", "display_name": name});
        let data = self.call(Method::POST, "/projects", body, 201).await;
        data["project"]["id"].as_str().unwrap().to_owned()
    }
    async fn create(&self, project: &str, what: &str, body: Value) -> String {
        let path = format!("/projects/{project}/canon/{what}");
        let data = self.call(Method::POST, &path, body, 201).await;
        data["id"].as_str().unwrap().to_owned()
    }
    /// `GET /canon/epics/{id}`, or `None` when it is not here.
    async fn epic(&self, id: &str) -> Option<Value> {
        let reply = self.s.gw.get(&format!("/canon/epics/{id}")).await.unwrap();
        (reply.status == 200).then(|| reply.body["data"].clone())
    }
    async fn edit(&self, id: &str, mut body: Value) -> u16 {
        body["expected_revision"] = self.epic(id).await.unwrap()["revision"].clone();
        let path = format!("/canon/epics/{id}");
        let reply = self.s.gw.patch(&path, body).await.unwrap();
        reply.status
    }
}

/// Polls `check` every 100 ms for up to 20 s.
async fn eventually<F, Fut>(what: &str, check: F)
where
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check().await {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test]
async fn canon_online_01_shared_project() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let fake = FakeButlerCloud::start().await?;
    let a = device(&fake, "CANON-ONLINE-01-A", A).await?;
    let b = device(&fake, "CANON-ONLINE-01-B", B).await?;
    let ap = a.project("Team").await;
    a.online(json!({"action": "link", "project_id": ap, "name": "Team"}))
        .await;
    a.online(json!({"action": "invite", "project_id": ap, "email": B, "role": "editor"}))
        .await;
    let bp = b.project("Team").await;
    let token = fake.invite_token(B).unwrap();
    b.online(json!({"action": "join", "project_id": bp, "token": token}))
        .await;
    let (on_a, on_b) = (&a, &b);
    let (ap_ref, bp_ref) = (ap.as_str(), bp.as_str());
    eventually("both links connected", move || async move {
        on_a.link(ap_ref).await["connection"] == "connected"
            && on_b.link(bp_ref).await["connection"] == "connected"
    })
    .await;

    // A creates and edits a 과제; B reaches it only through the `changed` frame (no read of its board first).
    let epic = a.create(&ap, "epics", json!({"title": "t0"})).await;
    assert_eq!(a.edit(&epic, json!({"title": "t1"})).await, 200);
    let id = epic.as_str();
    eventually("B sees A's edit", move || async move {
        on_b.epic(id).await.is_some_and(|e| e["title"] == "t1")
    })
    .await;

    // Same-field conflict: B edits from revision 1 and wins; A's edit from revision 1 is refused.
    let stale = a.epic(&epic).await.unwrap()["revision"].clone();
    assert_eq!(b.edit(&epic, json!({"title": "by B"})).await, 200);
    let path = format!("/canon/epics/{epic}");
    let reply =
        a.s.gw
            .patch(&path, json!({"title": "by A", "expected_revision": stale}))
            .await
            .unwrap();
    assert_eq!(reply.status, 409, "{}", reply.text);
    assert_eq!(reply.body["error"]["code"], "conflict");
    assert_eq!(reply.body["error"]["current"]["revision"], 2);

    // B opens a conversation from the 과제 and queues it there (session link + queue row).
    let path = format!("/canon/epics/{epic}/conversation");
    let opened = b.call(Method::POST, &path, json!({}), 200).await;
    let chat = opened["session_id"].as_str().unwrap().to_owned();
    let queue = json!({"op": "start_now", "epic_id": epic});
    b.call(
        Method::POST,
        &format!("/sessions/{chat}/canon/queue"),
        queue,
        200,
    )
    .await;
    let db =
        rusqlite::Connection::open(b.s.sandbox.data.join("agent-runtime/btcc.sqlite")).unwrap();
    let rows = "SELECT (SELECT count(*) FROM canon_session_epics)+(SELECT count(*) FROM canon_session_queue)";
    let count = || db.query_row(rows, [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(count(), 2);

    // B is removed: its project's Canon is empty here and its link is detached.
    let members = a
        .online(json!({"action": "members", "project_id": ap}))
        .await;
    let member = members["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["email"] == B)
        .unwrap();
    let removed =
        json!({"action": "remove_member", "project_id": ap, "account_id": member["account_id"]});
    a.online(removed).await;
    eventually("B's link is detached", move || async move {
        on_b.link(bp_ref).await["state"] == "detached"
    })
    .await;
    let board = b
        .call(
            Method::GET,
            &format!("/projects/{bp}/canon"),
            json!({}),
            200,
        )
        .await;
    assert_eq!(board["backlog"], json!([]));
    assert!(b.epic(&epic).await.is_none());
    assert_eq!(count(), 0);
    drop(db);
    a.s.finish().await?;
    b.s.finish().await
}
