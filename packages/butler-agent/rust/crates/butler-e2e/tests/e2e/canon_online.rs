//! Canon online: two devices share one project; Canon goes straight to the (stub) cloud API.
#![allow(clippy::unwrap_used, clippy::panic, reason = "test assertions")]

use std::time::{Duration, Instant};

use butler_e2e::e2e::{HarnessError, scenario::Scenario, scenario::Setup, security::AdminClient};
use reqwest::Method;
use serde_json::{Value, json};

mod cloud;
mod connection;
mod keep;
mod work;
use butler_e2e::e2e::cassette::Cassette;
use cloud::Cloud;

const A: &str = "a@example.com";
const B: &str = "b@example.com";

struct Device {
    s: Scenario,
    app: AdminClient,
}

/// A Setup with the Butler account on, signed in as `email`.
async fn device(cloud: &Cloud, name: &str, email: &str) -> Result<Device, HarnessError> {
    device_with(cloud, name, email, None).await
}
/// `model`: a stub model server URL (canon_link::stub) for a device that runs a 과제 step.
async fn device_with(
    cloud: &Cloud,
    name: &str,
    email: &str,
    model: Option<&str>,
) -> Result<Device, HarnessError> {
    let mut setup = Setup::new(name)?.env("BUTLER_CLOUD_API_URL", cloud.url_for(email));
    if let Some(url) = model {
        setup = setup
            .data_folder_token()
            .stub_cassette(Cassette::load("TOOL-01")?)
            .env("BUTLER_CHATGPT_API_BASE_URL", url);
    }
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
    let reply = app
        .send(
            Method::POST,
            "/setup/butler-account",
            Some(json!({"action": "start", "email": email})),
            &[],
        )
        .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    #[expect(clippy::expect_used, reason = "test assertion")]
    let code = reply.body["data"]["dev_code"]
        .as_str()
        .expect("the dev Worker returns dev_code")
        .to_owned();
    let reply = app
        .send(
            Method::POST,
            "/setup/butler-account",
            Some(json!({"action": "verify", "email": email, "code": code})),
            &[],
        )
        .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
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
    /// `GET /canon/epics/{id}` answers exactly 404 `work_model_not_found`: the 과제 does not exist on this device.
    async fn gone(&self, id: &str) -> bool {
        let reply = self.s.gw.get(&format!("/canon/epics/{id}")).await.unwrap();
        reply.status == 404 && reply.error_code() == Some("work_model_not_found")
    }
    async fn edit(&self, id: &str, mut body: Value) -> u16 {
        body["expected_revision"] = self.epic(id).await.unwrap()["revision"].clone();
        let path = format!("/canon/epics/{id}");
        let reply = self.s.gw.patch(&path, body).await.unwrap();
        reply.status
    }
}

/// A shares an empty project; B joins it as editor; both workers connected. Returns (A's, B's project id).
async fn share(cloud: &Cloud, a: &Device, b: &Device) -> (String, String) {
    let ap = a.project("Team").await;
    a.online(json!({"action": "link", "project_id": ap, "name": "Team"}))
        .await;
    let token = cloud.invite(a, &ap, B, "editor").await;
    let bp = b.project("Team").await;
    b.online(json!({"action": "join", "project_id": bp, "token": token}))
        .await;
    let (ap_ref, bp_ref) = (ap.as_str(), bp.as_str());
    eventually("both links connected", move || async move {
        a.link(ap_ref).await["connection"] == "connected"
            && b.link(bp_ref).await["connection"] == "connected"
    })
    .await;
    (ap, bp)
}
/// `email`'s account id in `project`'s space, from the owner's member list.
async fn member(owner: &Device, project: &str, email: &str) -> Value {
    let members = owner
        .online(json!({"action": "members", "project_id": project}))
        .await;
    members["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["email"] == email)
        .unwrap()["account_id"]
        .clone()
}
/// `GET /projects/{project}/canon` on `device`.
async fn board(device: &Device, project: &str) -> Value {
    device
        .call(
            Method::GET,
            &format!("/projects/{project}/canon"),
            json!({}),
            200,
        )
        .await
}
/// The `id`s of a card list, in order.
fn ids(list: &Value) -> Vec<String> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|card| card["id"].as_str().unwrap().to_owned())
        .collect()
}

/// Polls `check` every 100 ms for up to `limit`.
async fn within<F, Fut>(what: &str, limit: Duration, check: F)
where
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let deadline = Instant::now() + limit;
    while !check().await {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Polls `check` every 100 ms for up to 20 s.
async fn eventually<F, Fut>(what: &str, check: F)
where
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    within(what, Duration::from_secs(20), check).await;
}

#[tokio::test]
async fn canon_online_01_shared_project() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let Some(cloud) = Cloud::start().await? else {
        butler_e2e::skip!("BUTLER_E2E_CLOUD_DIR not set")
    };
    let a = device(&cloud, "CANON-ONLINE-01-A", A).await?;
    let b = device(&cloud, "CANON-ONLINE-01-B", B).await?;
    let (ap, bp) = share(&cloud, &a, &b).await;
    let on_b = &b;
    let bp_ref = bp.as_str();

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
    let account = member(&a, &ap, B).await;
    let removed = json!({"action": "remove_member", "project_id": ap, "account_id": account});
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
    assert!(b.gone(&epic).await);
    assert_eq!(count(), 0);
    drop(db);
    a.s.finish().await?;
    b.s.finish().await
}
