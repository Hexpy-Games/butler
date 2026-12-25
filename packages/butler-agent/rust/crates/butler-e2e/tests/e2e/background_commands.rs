//! Background commands: run_command `background` starts a job the
//! conversation holds; background_command reads, feeds and stops it; the
//! job's tree ends with its session and a crash leaves no orphan; a card-free
//! server opens through the content proxy with browser_open.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
use crate::access_tiers::stub::{self, Script, call};
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    scenario::{Access, Scenario, Setup},
    security::AdminClient,
};
use butler_platform::process_control::{Liveness, liveness};
use reqwest::Method;
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// A dev server: JSON of each request path, and an HMR socket that says "ready".
const SERVER: &str = r#"
Bun.serve({hostname:"127.0.0.1",port:Number(process.argv[2]),fetch(request,server){
 const url=new URL(request.url);
 if(url.pathname==="/hmr"&&server.upgrade(request))return;
 return Response.json({path:url.pathname+url.search});
},websocket:{open(ws){ws.send("ready")},message(){}}});
"#;

pub(crate) async fn scenario(
    name: &str,
    access: Access,
) -> Result<(Scenario, Arc<Script>, tokio::task::JoinHandle<()>), HarnessError> {
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new(name)?
        .access(access)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .env("PATH", std::env::var("PATH").expect("runner PATH"));
    std::fs::write(
        setup.sandbox.chat_folder("general")?.join("server.mjs"),
        SERVER,
    )?;
    Ok((setup.start().await?, script, server))
}

/// Runs one turn whose model calls are `calls`, in order.
pub(crate) async fn turn(
    s: &Scenario,
    script: &Script,
    chat: &str,
    prompt: &str,
    calls: Vec<Value>,
) -> Result<(), HarnessError> {
    script.rounds.lock().unwrap().insert(prompt.into(), calls);
    let (_, done) = s.turn(chat, prompt).await?;
    assert_eq!(done["state"], "delivered", "{done}\n{}", s.agent.logs());
    Ok(())
}

/// The text the model received for call `id`.
pub(crate) fn raw_output(script: &Script, id: &str) -> String {
    script
        .requests
        .lock()
        .unwrap()
        .iter()
        .rev()
        .filter_map(|request| request["input"].as_array())
        .flatten()
        .find(|item| item["type"] == "function_call_output" && item["call_id"] == id)
        .and_then(|item| item["output"].as_str())
        .unwrap_or_else(|| panic!("no output for {id}"))
        .to_owned()
}

/// The result the model received for call `id`, with its fields at the top.
pub(crate) fn output(script: &Script, id: &str) -> Value {
    let text = raw_output(script, id);
    let mut value: Value = serde_json::from_str(&text).unwrap();
    while value.get("status").is_none() {
        value = match value.get("output").or_else(|| value.get("result")) {
            Some(Value::String(inner)) => serde_json::from_str(inner).unwrap(),
            Some(inner) => inner.clone(),
            None => panic!("no tool result in {text}"),
        };
    }
    value
}

pub(crate) fn start(id: &str, command: &str, extra: &Value) -> Value {
    let mut args = json!({"command":command,"summary":"Background","background":true,
        "state_effect":"read_only"});
    args.as_object_mut()
        .unwrap()
        .extend(extra.as_object().cloned().unwrap_or_default());
    call(id, "run_command", &args)
}

pub(crate) fn job(id: &str, action: &str, extra: &Value) -> Value {
    let mut args = json!({"action":action});
    args.as_object_mut()
        .unwrap()
        .extend(extra.as_object().cloned().unwrap_or_default());
    call(id, "background_command", &args)
}

pub(crate) fn pid(value: &Value) -> u32 {
    u32::try_from(value["pid"].as_u64().unwrap()).unwrap()
}

pub(crate) async fn gone(pid: u32) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while liveness(pid) != Liveness::Gone {
        assert!(Instant::now() < deadline, "process {pid} survived");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn background_command_round_trip() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server) = scenario("BG-ROUND-TRIP", Access::Auto).await?;
    let echo = "echo ready; while IFS= read -r line; do echo \"got:$line\"; done";
    turn(
        &s,
        &script,
        "general",
        "Start the echo job.",
        vec![start("start", echo, &json!({}))],
    )
    .await?;
    let started = output(&script, "start");
    assert_eq!(started["status"], "ok", "{started}");
    assert_eq!(started["exited"], false, "{started}");
    assert_eq!(started["log"], "ready\n", "{started}");
    let (id, cursor) = (
        started["job_id"].clone(),
        started["cursor"].as_u64().unwrap(),
    );
    let since = json!({"job_id":id,"since":cursor});
    turn(
        &s,
        &script,
        "general",
        "Feed the job.",
        vec![
            job("idle", "logs", &since),
            job("input", "input", &json!({"job_id":id,"text":"hello\n"})),
        ],
    )
    .await?;
    let idle = output(&script, "idle");
    assert_eq!(
        (idle["text"].as_str(), idle["next"].as_u64()),
        (Some(""), Some(cursor))
    );
    assert_eq!(output(&script, "input")["status"], "ok");
    let mut read = Value::Null;
    for attempt in 0..10 {
        let id = format!("read-{attempt}");
        let prompt = format!("Read the job {attempt}.");
        turn(
            &s,
            &script,
            "general",
            &prompt,
            vec![job(&id, "logs", &since)],
        )
        .await?;
        read = output(&script, &id);
        if read["text"] != "" {
            break;
        }
    }
    assert_eq!(
        read["text"], "got:hello\n",
        "only text after the cursor: {read}"
    );
    assert_eq!(
        read["next"].as_u64(),
        Some(cursor + "got:hello\n".len() as u64)
    );
    turn(
        &s,
        &script,
        "general",
        "Stop the job.",
        vec![
            job("stop", "stop", &json!({"job_id":id})),
            job("list", "list", &json!({})),
        ],
    )
    .await?;
    assert_eq!(output(&script, "stop")["exited"], true);
    assert_eq!(output(&script, "list")["jobs"], json!([]));
    gone(pid(&started)).await;
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn archive_stops_job_tree() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server) = scenario("BG-ARCHIVE", Access::Auto).await?;
    let created = s.gw.post("/sessions", json!({"kind":"chat"})).await?;
    assert_eq!(created.status, 201, "{created:?}");
    let chat = created.data()["session"]["id"].as_str().unwrap().to_owned();
    let tree = "sleep 300 & echo child=$!; wait";
    turn(
        &s,
        &script,
        &chat,
        "Start the tree.",
        vec![start("tree", tree, &json!({}))],
    )
    .await?;
    let started = output(&script, "tree");
    assert_eq!(started["status"], "ok", "{started}");
    let child: u32 = started["log"]
        .as_str()
        .and_then(|log| log.trim().strip_prefix("child="))
        .and_then(|pid| pid.parse().ok())
        .unwrap_or_else(|| panic!("no grandchild pid: {started}"));
    assert_eq!(liveness(child), Liveness::Running);
    let archived =
        s.gw.post(&format!("/sessions/{chat}/archive"), json!({}))
            .await?;
    assert_eq!(archived.status, 200, "{archived:?}");
    gone(pid(&started)).await;
    gone(child).await;
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn restart_reaps_recorded_orphan() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut s, script, server) = scenario("BG-REAP", Access::Auto).await?;
    turn(
        &s,
        &script,
        "general",
        "Start the sleeper.",
        vec![start("sleeper", "exec sleep 300", &json!({}))],
    )
    .await?;
    let started = output(&script, "sleeper");
    assert_eq!(started["status"], "ok", "{started}");
    s.agent.kill9()?;
    assert_eq!(
        liveness(pid(&started)),
        Liveness::Running,
        "the crash leaves the orphan"
    );
    s.gw = s.agent.start_again().await?;
    gone(pid(&started)).await;
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn card_free_server_through_viewer() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server) = scenario("BG-VIEWER", Access::Auto).await?;
    let admin = AdminClient::new(s.gw.clone(), s.agent.launch.admin_credential().unwrap());
    let stream = reqwest::Client::new()
        .get(format!("{}/internal/browser-host", s.gw.base))
        .bearer_auth(&s.gw.token)
        .header("x-butler-admin", &admin.admin)
        .send()
        .await?;
    let (opened, host) = tokio::sync::oneshot::channel();
    tokio::spawn(serve_host(stream, admin, opened));
    let port = std::net::TcpListener::bind("127.0.0.1:0")?
        .local_addr()?
        .port();
    let serve = start(
        "serve",
        &format!("bun server.mjs {port}"),
        &json!({"state_effect":"mutation","port":port}),
    );
    let open = call(
        "open",
        "browser_open",
        &json!({"url":format!("http://localhost:{port}/docs/page.html?x=1")}),
    );
    turn(
        &s,
        &script,
        "general",
        "Serve and open the docs.",
        vec![serve, open],
    )
    .await?;
    let started = output(&script, "serve");
    assert_eq!(
        (started["status"].as_str(), started["exited"].as_bool()),
        (Some("ok"), Some(false)),
        "{started}"
    );
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let cards: i64 = db.query_row("SELECT count(*) FROM btcc_authority_requests", [], |r| {
        r.get(0)
    })?;
    assert_eq!(cards, 0, "card-free");
    let url = tokio::time::timeout(Duration::from_secs(5), host)
        .await
        .unwrap()
        .unwrap();
    assert!(
        url.contains("/__p/") && url.ends_with("/docs/page.html?x=1"),
        "{url}"
    );
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let bootstrap = client.get(&url).send().await?;
    assert_eq!(bootstrap.status(), 303);
    assert_eq!(bootstrap.headers()["location"], "/docs/page.html?x=1");
    let cookie = bootstrap.headers()["set-cookie"].to_str().unwrap();
    let cookie = cookie.split(';').next().unwrap().to_owned();
    let origin = reqwest::Url::parse(&url)
        .unwrap()
        .origin()
        .ascii_serialization();
    let served: Value = client
        .get(format!("{origin}/docs/page.html?x=1"))
        .header("cookie", &cookie)
        .send()
        .await?
        .json()
        .await?;
    assert_eq!(served["path"], "/docs/page.html?x=1");
    let upgraded = websocket(&origin, &cookie).await;
    assert!(
        upgraded.starts_with("HTTP/1.1 101") && upgraded.contains("ready"),
        "{upgraded}"
    );
    let stopped =
        s.gw.post(
            &format!(
                "/sessions/general/background-commands/{}/stop",
                started["job_id"].as_str().unwrap()
            ),
            json!({}),
        )
        .await?;
    assert_eq!(stopped.status, 200, "{stopped:?}");
    gone(pid(&started)).await;
    s.finish().await?;
    server.abort();
    Ok(())
}

/// A browser host that answers the conversation's tab.open and reports its URL.
async fn serve_host(
    mut stream: reqwest::Response,
    admin: AdminClient,
    opened: tokio::sync::oneshot::Sender<String>,
) -> Result<(), HarnessError> {
    let mut buffer = String::new();
    let mut opened = Some(opened);
    loop {
        let frame = crate::browser_delegation_support::next_frame(&mut stream, &mut buffer).await?;
        let op = frame["op"].as_str().unwrap_or("");
        if op.starts_with("use.") || frame["id"].is_null() {
            continue;
        }
        let result = match op {
            "tabs.list" => json!({"tabs":[]}),
            "tab.open" => {
                let url = frame["args"]["url"].as_str().unwrap().to_owned();
                if let Some(opened) = opened.take() {
                    let _ = opened.send(url.clone());
                }
                json!({"status":"ok","tab":"view-tab","url":url,"title":"Docs"})
            }
            _ => json!({"status":"refused","reason":"unsupported_op"}),
        };
        let path = format!(
            "/internal/browser-host/results/{}",
            frame["id"].as_str().unwrap()
        );
        let reply = admin.send(Method::POST, &path, Some(result), &[]).await?;
        assert_eq!(reply.status, 200, "{}", reply.text);
    }
}

async fn websocket(origin: &str, cookie: &str) -> String {
    let url = reqwest::Url::parse(origin).unwrap();
    let authority = format!("127.0.0.1:{}", url.port().unwrap());
    let mut stream = tokio::net::TcpStream::connect(&authority).await.unwrap();
    stream.write_all(format!("GET /hmr HTTP/1.1\r\nHost: {authority}\r\nOrigin: {origin}\r\nCookie: {cookie}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n").as_bytes()).await.unwrap();
    let mut received = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), async {
        let mut chunk = [0; 4096];
        while !String::from_utf8_lossy(&received).contains("ready") {
            let n = stream.read(&mut chunk).await.unwrap();
            if n == 0 {
                break;
            }
            received.extend_from_slice(&chunk[..n]);
        }
    })
    .await;
    String::from_utf8_lossy(&received).into_owned()
}

/// A running project-write job does not hold the project from a foreground
/// project-write command (the Linux generated-folder lease is shared).
#[tokio::test]
async fn background_project_write_does_not_block_foreground() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        butler_platform::command_sandbox::linux_test_host(),
        "Linux project-write lease"
    );
    let (s, script, server) = scenario("BG-PROJECT-WRITE", Access::Auto).await?;
    let mutation = json!({"state_effect":"mutation"});
    turn(
        &s,
        &script,
        "general",
        "Start the writer.",
        vec![start("writer", "sleep 30", &mutation)],
    )
    .await?;
    let started = output(&script, "writer");
    assert_eq!(started["status"], "ok", "{started}");
    // The job ran on the project-write path: it holds its project's run lock.
    let generated: Vec<_> =
        std::fs::read_dir(s.sandbox.data.join("sandbox-generated"))?.collect::<Result<_, _>>()?;
    assert_eq!(generated.len(), 1, "{generated:?}");
    assert!(generated[0].path().join("runs").exists());
    let foreground = call(
        "now",
        "run_command",
        &json!({"command":"true","summary":"Foreground","state_effect":"mutation"}),
    );
    turn(&s, &script, "general", "Write now.", vec![foreground]).await?;
    let now = raw_output(&script, "now");
    assert!(now.contains("\"exit_code\":0"), "{now}");
    // A foreground run held by the lease would end only after the job's 30 s.
    turn(
        &s,
        &script,
        "general",
        "Stop the writer.",
        vec![
            job("running", "status", &json!({"job_id":started["job_id"]})),
            job("stop", "stop", &json!({"job_id":started["job_id"]})),
        ],
    )
    .await?;
    assert_eq!(output(&script, "running")["exited"], false);
    assert_eq!(output(&script, "stop")["exited"], true);
    s.finish().await?;
    server.abort();
    Ok(())
}
