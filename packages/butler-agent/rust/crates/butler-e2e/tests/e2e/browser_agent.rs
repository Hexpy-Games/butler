//! Real gateway ownership fences, before anything reaches the Electron host.
use butler_e2e::e2e::{HarnessError, scenario::Setup, security::AdminClient};
use reqwest::Method;
use serde_json::json;

#[tokio::test]
async fn browser_ownership_and_control_fence_before_dispatch() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("BROWSER-OWNERSHIP")?.start().await?;
    let admin = AdminClient::new(s.gw.clone(), s.agent.launch.admin_credential().unwrap());
    let denied =
        s.gw.post("/internal/browser-host/events", json!({"tabs":[]}))
            .await?;
    assert_eq!(denied.status, 403);
    let event = json!({"tabs":[
        {"id":"mine","owner":"mine","profile":"signed_in","epoch":1,"holder":"user"},
        {"id":"other","owner":"conversation:other","profile":"signed_out","epoch":1,"holder":"agent"},
        {"id":"owned","owner":"conversation:general","profile":"signed_out","epoch":2,"holder":"user"},
        {"id":"private","owner":"conversation:general","profile":"signed_out","epoch":1,"holder":"agent","url":"http://127.0.0.1/"}
    ]});
    assert_eq!(
        admin
            .send(
                Method::POST,
                "/internal/browser-host/events",
                Some(event),
                &[]
            )
            .await?
            .status,
        200
    );
    for (tab, reason) in [
        ("mine", "not_your_tab"),
        ("other", "not_your_tab"),
        ("owned", "user_control"),
        ("private", "navigation_denied"),
    ] {
        let response = admin
            .send(
                Method::POST,
                "/internal/browser/calls",
                Some(json!({"op":"tab.observe","session":"general","tab":tab,"args":{}})),
                &[],
            )
            .await?;
        assert_eq!(response.status, 200, "{}", response.text);
        assert!(response.text.contains(reason), "{}", response.text);
        let response = admin
            .send(
                Method::POST,
                "/internal/browser/calls",
                Some(json!({
                    "op":"tab.act","session":"general","tab":tab,
                    "args":{"steps":[{"action":"click","ref":"e1"},{"action":"click","ref":"e2"}]}
                })),
                &[],
            )
            .await?;
        assert_eq!(response.status, 200, "{}", response.text);
        let result: serde_json::Value = serde_json::from_str(&response.text).unwrap();
        let steps = result["steps"].as_array().expect("one receipt per step");
        assert_eq!(steps.len(), 2);
        if tab != "private" {
            let close = admin
                .send(
                    Method::POST,
                    "/internal/browser/calls",
                    Some(json!({
                        "op":"tab.close","session":"general","tab":tab,"args":{}
                    })),
                    &[],
                )
                .await?;
            assert_eq!(close.status, 200);
            assert!(close.text.contains(reason), "{}", close.text);
        }
        for step in steps {
            assert_eq!(step["status"], "not_dispatched");
            assert_eq!(step["reason"], reason);
        }
    }
    for url in [
        "file:///etc/passwd",
        "http://127.0.0.1/",
        "http://169.254.169.254/",
        "http://10.0.0.1/", // privacy-hygiene: allow-private-ip (denied LAN fixture)
    ] {
        let response = admin
            .send(
                Method::POST,
                "/internal/browser/calls",
                Some(json!({"op":"tab.open","session":"general","args":{"url":url}})),
                &[],
            )
            .await?;
        assert_eq!(response.status, 400, "{url}: {}", response.text);
    }
    s.finish().await
}

#[tokio::test]
async fn moved_browser_tab_fences_previous_owner() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("BROWSER-MOVE")?.start().await?;
    let admin = AdminClient::new(s.gw.clone(), s.agent.launch.admin_credential().unwrap());
    for owner in ["general", "destination"] {
        let snapshot = json!({"tabs":[{"id":"moved", "owner":format!("conversation:{owner}"),
            "profile":"signed_out", "epoch":2, "holder":"agent", "url":"https://example.com/"}]});
        assert_eq!(
            admin
                .send(
                    Method::POST,
                    "/internal/browser-host/events",
                    Some(snapshot),
                    &[]
                )
                .await?
                .status,
            200
        );
    }
    for op in [
        "tab.observe",
        "tab.prepare",
        "tab.act",
        "tab.wait",
        "tab.waiting",
        "tab.close",
    ] {
        let result = admin
            .send(
                Method::POST,
                "/internal/browser/calls",
                Some(json!({
                    "op":op, "session":"general", "tab":"moved",
                    "args":{"steps":[{"action":"click","ref":"e1"}]}
                })),
                &[],
            )
            .await?;
        assert_eq!(result.status, 200);
        assert!(
            result.text.contains("not_your_tab"),
            "{op}: {}",
            result.text
        );
    }
    let result = admin
        .send(
            Method::POST,
            "/internal/browser/calls",
            Some(json!({
                "op":"tab.observe", "session":"destination", "tab":"moved", "args":{}
            })),
            &[],
        )
        .await?;
    assert!(
        result.text.contains("no_browser"),
        "new owner passed ownership fence: {}",
        result.text
    );
    s.finish().await
}

#[tokio::test]
async fn browser_move_reports_owner_changed_for_pending_observation() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("BROWSER-MOVE-INFLIGHT")?.start().await?;
    let admin = AdminClient::new(s.gw.clone(), s.agent.launch.admin_credential().unwrap());
    let mut stream = reqwest::Client::new()
        .get(format!("{}/internal/browser-host", s.gw.base))
        .bearer_auth(&s.gw.token)
        .header("x-butler-admin", &admin.admin)
        .send()
        .await?;
    assert_eq!(stream.status(), 200);
    for owner in ["general", "destination"] {
        let snapshot = json!({"tabs":[{"id":"moved", "owner":format!("conversation:{owner}"),
            "profile":"signed_out", "epoch":2, "holder":"agent", "url":"https://example.com/"}]});
        assert_eq!(
            admin
                .send(
                    Method::POST,
                    "/internal/browser-host/events",
                    Some(snapshot),
                    &[]
                )
                .await?
                .status,
            200
        );
        if owner == "general" {
            let caller = AdminClient::new(s.gw.clone(), admin.admin.clone());
            let pending = tokio::spawn(async move {
                caller
                    .send(
                        Method::POST,
                        "/internal/browser/calls",
                        Some(json!({
                            "op":"tab.observe","session":"general","tab":"moved","args":{}
                        })),
                        &[],
                    )
                    .await
            });
            let mut buffer = String::new();
            let _ = crate::browser_delegation_support::next_frame(&mut stream, &mut buffer).await?;
            let frame =
                crate::browser_delegation_support::next_frame(&mut stream, &mut buffer).await?;
            assert_eq!(frame["pointer"]["mode"], "observe");
            let moved = json!({"tabs":[{"id":"moved","owner":"conversation:destination",
                "profile":"signed_out","epoch":3,"holder":"agent","url":"https://example.com/"}]});
            admin
                .send(
                    Method::POST,
                    "/internal/browser-host/events",
                    Some(moved),
                    &[],
                )
                .await?;
            admin
                .send(
                    Method::POST,
                    &format!(
                        "/internal/browser-host/results/{}",
                        frame["id"].as_str().unwrap()
                    ),
                    Some(json!({"status":"ok","tab":"moved","text":"new owner's private page"})),
                    &[],
                )
                .await?;
            let result = pending.await.unwrap()?;
            assert!(result.text.contains("owner_changed"), "{}", result.text);
            assert!(!result.text.contains("private page"));
        }
    }
    drop(stream);
    s.finish().await
}

/// Popup policy comes from Rust, including an exact auth/utility list, never the page.
#[tokio::test]
async fn browser_popup_policy_is_runtime_owned() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("BROWSER-POPUP-POLICY")?.start().await?;
    let admin = AdminClient::new(s.gw.clone(), s.agent.launch.admin_credential().unwrap());
    let host = reqwest::Client::new()
        .get(format!("{}/internal/browser-host", s.gw.base))
        .header("authorization", format!("Bearer {}", s.gw.token))
        .header("x-butler-admin", s.agent.launch.admin_credential().unwrap())
        .send()
        .await
        .expect("fixture host connection");
    let call_admin = admin.clone();
    let call = tokio::spawn(async move {
        call_admin.send(Method::POST, "/internal/browser/calls", Some(json!({
            "op":"tab.open","session":"general","args":{"url":"https://shop.example.com","policy":{"popup_hosts":["evil.test"]}}
        })), &[]).await
    });
    use futures_util::StreamExt;
    let mut stream = host.bytes_stream();
    let mut body = String::new();
    let frame = loop {
        let chunk = stream.next().await.unwrap().unwrap();
        body.push_str(&String::from_utf8_lossy(&chunk));
        let found = body
            .lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(line.trim()).ok())
            .find(|frame| frame["op"] == "tab.open");
        if let Some(frame) = found {
            break frame;
        }
    };
    let policy = &frame["args"]["policy"];
    assert_eq!(policy["popup_sites"], json!(["example.com"]));
    let hosts = policy["popup_hosts"].as_array().unwrap();
    assert!(hosts.contains(&json!("accounts.google.com")));
    assert!(hosts.contains(&json!("postcode.map.daum.net")));
    assert!(!hosts.contains(&json!("evil.test")));
    assert!(
        !hosts.contains(&json!("paypal.com")),
        "payment requires an owner decision"
    );
    admin
        .send(
            Method::POST,
            &format!(
                "/internal/browser-host/results/{}",
                frame["id"].as_str().unwrap()
            ),
            Some(json!({"status":"ok"})),
            &[],
        )
        .await?;
    assert_eq!(call.await.unwrap()?.status, 200);
    drop(stream);
    s.finish().await
}

#[tokio::test]
async fn browser_host_detach_preserves_delivered_answer() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    detach_with_pending_call(true).await
}

#[tokio::test]
async fn browser_host_detach_reports_unanswered_call_lost() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    detach_with_pending_call(false).await
}

#[allow(clippy::unwrap_used, reason = "test assertions")]
async fn detach_with_pending_call(answer: bool) -> Result<(), HarnessError> {
    let s = Setup::new("BROWSER-DETACH-PENDING")?.start().await?;
    let admin = AdminClient::new(s.gw.clone(), s.agent.launch.admin_credential().unwrap());
    let mut stream = reqwest::Client::new()
        .get(format!("{}/internal/browser-host", s.gw.base))
        .bearer_auth(&s.gw.token)
        .header("x-butler-admin", &admin.admin)
        .send()
        .await?;
    assert_eq!(stream.status(), 200);
    let published = admin
        .send(
            Method::POST,
            "/internal/browser-host/events",
            Some(json!({
                "tabs":[{"id":"page","owner":"conversation:general","profile":"signed_out",
                    "epoch":1,"holder":"agent","url":"https://example.com/"}]
            })),
            &[],
        )
        .await?;
    assert_eq!(published.status, 200, "{}", published.text);
    let caller = admin.clone();
    let pending = tokio::spawn(async move {
        caller
            .send(
                Method::POST,
                "/internal/browser/calls",
                Some(json!({
                    "op":"tab.observe","session":"general","tab":"page","args":{}
                })),
                &[],
            )
            .await
    });
    let mut buffer = String::new();
    let started = crate::browser_delegation_support::next_frame(&mut stream, &mut buffer).await?;
    assert_eq!(started["op"], "use.started");
    let frame = crate::browser_delegation_support::next_frame(&mut stream, &mut buffer).await?;
    assert_eq!(frame["op"], "tab.observe");
    let delivered = json!({"status":"ok","tab":"page","text":"complete page contents"});
    if answer {
        let accepted = admin
            .send(
                Method::POST,
                &format!(
                    "/internal/browser-host/results/{}",
                    frame["id"].as_str().unwrap()
                ),
                Some(delivered.clone()),
                &[],
            )
            .await?;
        assert_eq!(accepted.status, 200, "{}", accepted.text);
    }
    drop(stream);
    let result = pending.await.unwrap()?;
    assert_eq!(result.status, 200, "{}", result.text);
    if answer {
        assert_eq!(result.body, delivered);
    } else {
        assert_eq!(
            result.body,
            json!({"status":"unknown","reason":"browser_host_lost"})
        );
    }
    s.finish().await
}

#[tokio::test]
async fn user_message_gives_back_held_tabs() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("BROWSER-MESSAGE-GIVE-BACK")?.start().await?;
    let admin = AdminClient::new(s.gw.clone(), s.agent.launch.admin_credential().unwrap());
    let mut stream = reqwest::Client::new()
        .get(format!("{}/internal/browser-host", s.gw.base))
        .bearer_auth(&s.gw.token)
        .header("x-butler-admin", &admin.admin)
        .send()
        .await?;
    assert_eq!(stream.status(), 200);
    let published = admin
        .send(
            Method::POST,
            "/internal/browser-host/events",
            Some(json!({"tabs":[{"id":"page","owner":"conversation:general",
                "profile":"signed_out","epoch":1,"holder":"user","url":"https://example.com/"}]})),
            &[],
        )
        .await?;
    assert_eq!(published.status, 200, "{}", published.text);
    let sent =
        s.gw.post("/messages", json!({"chat_id":"general","text":"done"}))
            .await?;
    assert_eq!(sent.status, 202, "{}", sent.text);
    let mut buffer = String::new();
    loop {
        let frame = crate::browser_delegation_support::next_frame(&mut stream, &mut buffer).await?;
        if frame["op"] == "use.given_back" {
            assert_eq!(frame["session"], "general");
            break;
        }
    }
    drop(stream);
    s.finish().await
}
