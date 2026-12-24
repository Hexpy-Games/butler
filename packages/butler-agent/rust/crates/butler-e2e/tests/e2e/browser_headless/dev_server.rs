use super::{
    support::{call, hidden_app, node, open},
    text,
};
use butler_e2e::e2e::{HarnessError, security::AdminClient};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::Notify,
    task::JoinSet,
};

/// A page that waits for one script while it is parsed, then adds a frame that waits for another.
const NEXT: &str = r#"<p>next page</p><script>addEventListener("load", () => { const frame = document.createElement("iframe"); frame.srcdoc = '<p>frame start</p><script src="/frame.js"><\/script><p>frame end</p>'; document.body.append(frame); })</script><script src="/page.js"></script><p>page end</p>"#;

pub(super) async fn opens_a_loopback_dev_server(admin: &AdminClient) -> Result<(), HarnessError> {
    let app = TcpListener::bind("127.0.0.1:0").await?;
    let api = TcpListener::bind("127.0.0.1:0").await?;
    let app_port = app.local_addr()?.port();
    let api_port = api.local_addr()?.port();
    let page = format!(
        r#"<p id="out">waiting</p>
<script>fetch("http://localhost:{api_port}/").then(r => r.text()).then(t => {{ out.textContent = "api: " + t; }})</script>
<a href="http://localhost:{app_port}/next">Next</a>"#
    );
    let held = Arc::new([Notify::new(), Notify::new()]);
    // The App executor answers a text observation only after the load, so there nothing is held.
    if hidden_app() {
        held[0].notify_one();
        held[1].notify_one();
    }
    let mut servers = JoinSet::new();
    for (listener, page) in [(app, Some(page)), (api, None)] {
        let held = held.clone();
        servers.spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let page = page.clone();
                let held = held.clone();
                tokio::spawn(async move {
                    let mut request = Vec::new();
                    let mut buffer = [0; 1024];
                    while !request.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
                        let Ok(n) = stream.read(&mut buffer).await else {
                            return;
                        };
                        if n == 0 {
                            return;
                        }
                        request.extend_from_slice(&buffer[..n]);
                    }
                    let request = String::from_utf8_lossy(&request);
                    let path = request.lines().next().and_then(|line| line.split_ascii_whitespace().nth(1));
                    let (headers, body) = match page.as_deref() {
                        Some(page) if path == Some("/") => ("Content-Type: text/html\r\n", page),
                        Some(_) if path == Some("/page.js") => {
                            held[0].notified().await;
                            ("Content-Type: text/javascript\r\n", "")
                        }
                        Some(_) if path == Some("/frame.js") => {
                            held[1].notified().await;
                            ("Content-Type: text/javascript\r\n", "")
                        }
                        Some(_) => ("Content-Type: text/html\r\n", NEXT),
                        None => (
                            "Content-Type: text/plain\r\nAccess-Control-Allow-Origin: *\r\n",
                            "ok-from-api",
                        ),
                    };
                    let response = format!(
                        "HTTP/1.1 200 OK\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(response.as_bytes()).await;
                });
            }
        });
    }

    let me = "general";
    let opened = open(admin, me, &format!("http://localhost:{app_port}/")).await?;
    assert_eq!(opened["status"], "ok", "{opened}");
    let tab = &opened["tab"];
    let mut observed = Value::Null;
    for _ in 0..50 {
        observed = call(admin, me, "tab.observe", tab, json!({"settle":true})).await?;
        if text(&observed).contains("api: ok-from-api") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(text(&observed).contains("api: ok-from-api"), "{observed}");

    let next = node(&observed, "link", "Next")["ref"].clone();
    let steps = json!([{"action":"click","ref":next}]);
    let prepared = call(
        admin,
        me,
        "tab.prepare",
        tab,
        json!({"observation":observed["obs"],"steps":steps}),
    )
    .await?;
    call(
        admin,
        me,
        "tab.act",
        tab,
        json!({"observation":observed["obs"],"steps":steps,"prepared_steps":prepared["steps"]}),
    )
    .await?;
    let next = call(admin, me, "tab.observe", tab, json!({"settle":true})).await?;
    assert_ne!(next["reason"], "not_your_tab", "{next}");
    assert!(text(&next).contains("next page"), "{next}");
    if !hidden_app() {
        unfinished_frames_say_so(admin, tab, &next, &held).await?;
    }
    call(admin, me, "tab.close", tab, json!({})).await?;
    Ok(())
}

/// A frame read while it is still parsed is marked; once loaded it is complete.
async fn unfinished_frames_say_so(
    admin: &AdminClient,
    tab: &Value,
    next: &Value,
    held: &[Notify; 2],
) -> Result<(), HarnessError> {
    let me = "general";
    assert!(!text(next).contains("page end"), "{next}");
    assert_eq!(next["frames"][0]["loading"], true, "{next}");

    held[0].notify_one();
    let mut parsed = Value::Null;
    for _ in 0..50 {
        parsed = call(admin, me, "tab.observe", tab, json!({"settle":true})).await?;
        if text(&parsed).contains("frame start") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(text(&parsed).contains("frame start"), "{parsed}");
    assert_eq!(parsed["status"], "ok", "{parsed}");
    assert!(text(&parsed).contains("page end"), "{parsed}");
    assert!(parsed["frames"][0]["loading"].is_null(), "{parsed}");
    assert_eq!(parsed["frames"][1]["loading"], true, "{parsed}");
    assert!(!text(&parsed).contains("frame end"), "{parsed}");

    held[1].notify_one();
    let mut loaded = Value::Null;
    for _ in 0..50 {
        loaded = call(admin, me, "tab.observe", tab, json!({"settle":true})).await?;
        if loaded["frames"][1]["loading"].is_null() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(loaded["frames"][1].is_object(), "{loaded}");
    assert!(loaded["frames"][1]["loading"].is_null(), "{loaded}");
    assert!(text(&loaded).contains("page end"), "{loaded}");
    assert!(text(&loaded).contains("frame end"), "{loaded}");
    Ok(())
}
