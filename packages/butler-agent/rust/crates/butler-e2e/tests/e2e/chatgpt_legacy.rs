//! The legacy ChatGPT sign-in through public routes, using only a local authority.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
use super::chatgpt_sign_in::{account, saved, settle, start};
use super::computer_account::{Deployed, deployed};
use super::setup_oauth::auth_param;
use butler_e2e::e2e::{
    HarnessError,
    agent::Launch,
    fake_chatgpt::{FakeChatGptAuthority, Refusal},
    gateway::turn_state,
    provider::Script,
    scenario::{Scenario, Setup},
};
use reqwest::Method;
use serde_json::{Value, json};
use std::{path::Path, process::Stdio};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};

fn setup(id: &str, authority: &FakeChatGptAuthority, rounds: usize) -> Result<Setup, HarnessError> {
    Ok(registered_port_setup(id, authority, rounds)?.env("BUTLER_CHATGPT_OAUTH_PORT", "0"))
}
fn registered_port_setup(
    id: &str,
    authority: &FakeChatGptAuthority,
    rounds: usize,
) -> Result<Setup, HarnessError> {
    Ok(Setup::new(id)?
        .without_credential()
        .synthetic(Script {
            rounds,
            path_for: Box::new(|_| "Cargo.toml".into()),
            final_text: "legacy reply".into(),
        })
        .env("BUTLER_CHATGPT_AUTH_ISSUER", &authority.issuer))
}
async fn started(setup: Setup, authority: &FakeChatGptAuthority) -> Result<Scenario, HarnessError> {
    let s = setup.start().await?;
    s.provider()?.chatgpt_authority(&authority.issuer);
    Ok(s)
}
/// Starts a sign-in, plays the browser and returns the settled flow.
async fn sign_in(
    s: &Scenario,
    authority: &FakeChatGptAuthority,
    body: Value,
) -> Result<Value, HarnessError> {
    let flow = start(s, body).await?;
    authority.browser(&flow).await?;
    settle(s, &flow).await
}
async fn flow_now(s: &Scenario, flow: &Value) -> Result<Value, HarnessError> {
    let id = flow["flow_id"].as_str().unwrap();
    Ok(s.gw
        .get(&format!("/setup/oauth/{id}"))
        .await?
        .data()
        .clone())
}
async fn cancel(s: &Scenario, flow: &Value) -> Result<(), HarnessError> {
    let id = flow["flow_id"].as_str().unwrap();
    s.gw.post(&format!("/setup/oauth/{id}/cancel"), json!({}))
        .await?;
    Ok(())
}
async fn sign_out(s: &Scenario) -> Result<Value, HarnessError> {
    let reply =
        s.gw.post("/setup/chatgpt-account/sign-out", json!({}))
            .await?;
    Ok(reply.data().clone())
}
async fn turn(s: &Scenario, text: &str) -> Result<Value, HarnessError> {
    Ok(s.turn("general", text).await?.1)
}
fn credential_bytes(s: &Scenario) -> Result<Vec<u8>, HarnessError> {
    Ok(std::fs::read(s.sandbox.data.join("auth/chatgpt.json"))?)
}
fn expire_saved(s: &Scenario) -> Result<(), HarnessError> {
    let mut raw = saved(s)?;
    raw["expires_at"] = (chrono::Utc::now().timestamp_millis() - 1_000).into();
    butler_platform::secure_fs::replace_private(
        &s.sandbox.data.join("auth/chatgpt.json"),
        |file| {
            use std::io::Write;
            file.write_all(raw.to_string().as_bytes())
        },
        std::convert::identity,
    )?;
    Ok(())
}
fn refreshes(authority: &FakeChatGptAuthority) -> usize {
    authority
        .seen()
        .iter()
        .filter(|r| r.path == "legacy_token")
        .filter(|r| {
            r.params
                .get("grant_type")
                .is_some_and(|g| g == "refresh_token")
        })
        .count()
}

#[tokio::test]
async fn leg_official_refused_then_legacy_chat() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let authority = FakeChatGptAuthority::start().await?;
    let s = started(setup("LEG-REFUSED", &authority, 1)?, &authority).await?;
    crate::outbound_http_support::logging(&s, "full").await?;
    authority.refuse(Some(Refusal::Page));
    let official = start(&s, json!({})).await?;
    let page = reqwest::get(official["auth_url"].as_str().unwrap()).await?;
    assert_eq!(page.status().as_u16(), 403);
    assert_eq!(flow_now(&s, &official).await?["status"], "pending");

    let legacy = start(&s, json!({"kind":"legacy"})).await?;
    assert_eq!(flow_now(&s, &official).await?["status"], "cancelled");
    let redirect = official["redirect_uri"].as_str().unwrap();
    let port = url::Url::parse(redirect).unwrap().port().unwrap();
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
    let state = auth_param(&official, "state");
    let late = reqwest::get(format!("{redirect}?state={state}&code=late")).await;
    assert!(late.is_err(), "the cancelled official callback answered");
    assert_eq!(account(&s).await?["status"], "signed_out");
    let legacy_redirect = legacy["redirect_uri"].as_str().unwrap();
    let wrong = reqwest::get(format!("{legacy_redirect}?state=wrong&code=late")).await?;
    assert_eq!(wrong.status().as_u16(), 400);
    assert_eq!(flow_now(&s, &legacy).await?["status"], "pending");

    authority.browser(&legacy).await?;
    assert_eq!(settle(&s, &legacy).await?["status"], "completed");
    let view = account(&s).await?;
    assert_eq!(view["status"], "signed_in");
    assert_eq!(view["sign_in"], "legacy");
    let raw = saved(&s)?;
    assert!(raw["sign_in"] == "legacy" && raw["account_id"] == "e2e-account");
    let seen = authority.seen();
    let authorize = &seen
        .iter()
        .find(|r| r.path == "legacy_authorize")
        .unwrap()
        .params;
    let form = &seen
        .iter()
        .find(|r| r.path == "legacy_token")
        .unwrap()
        .params;
    let verifier = form["code_verifier"].clone();
    let matches = butler_models::models::pkce_challenge(&verifier) == authorize["code_challenge"];
    assert!(matches, "PKCE challenge");

    assert_eq!(turn_state(&turn(&s, "read the file").await?), "delivered");
    let last = s.provider()?.requests().pop().unwrap();
    assert!(last.to_string().contains("function_call_output"));

    let mut shown = vec![s.agent.logs()];
    for path in [
        "/logs?category=http.client&limit=1000",
        "/setup/chatgpt-account",
        "/model-catalog",
    ] {
        shown.push(s.gw.get(path).await?.text);
    }
    let mut secrets = authority.issued();
    secrets.push(verifier);
    for secret in &secrets {
        let leaked = shown.iter().any(|text| text.contains(secret.as_str()));
        assert!(!leaked, "a sign-in secret was shown");
    }
    s.finish().await
}

#[tokio::test]
async fn leg_official_error_then_legacy_sign_in() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let authority = FakeChatGptAuthority::start().await?;
    let s = started(setup("LEG-ERROR", &authority, 0)?, &authority).await?;
    for (refusal, error) in [
        (Refusal::Callback, "oauth_denied"),
        (Refusal::Token, "oauth_exchange_failed"),
    ] {
        authority.refuse(Some(refusal));
        let failed = sign_in(&s, &authority, json!({})).await?;
        assert_eq!(failed["status"], "failed");
        assert_eq!(failed["error"], error);
        let done = sign_in(&s, &authority, json!({"kind":"legacy"})).await?;
        assert_eq!(done["status"], "completed");
        sign_out(&s).await?;
    }
    s.finish().await
}

#[tokio::test]
async fn leg_refresh_survives_restart_and_sign_out() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let authority = FakeChatGptAuthority::start().await?;
    let mut s = started(setup("LEG-REFRESH", &authority, 0)?, &authority).await?;
    s.gw.patch(
        "/sessions/general",
        json!({"title":"Legacy refresh verification"}),
    )
    .await?;
    let legacy = json!({"kind":"legacy"});
    let done = sign_in(&s, &authority, legacy.clone()).await?;
    assert_eq!(done["status"], "completed");
    authority.expire_legacy_access();
    assert_eq!(turn_state(&turn(&s, "after expiry").await?), "delivered");
    assert_eq!(refreshes(&authority), 1);

    s.agent.terminate().await?;
    expire_saved(&s)?;
    let old = saved(&s)?;
    s.gw = s.agent.start_again().await?;
    // The memory job the stop interrupted may use the token first: one refresh serves both.
    assert_eq!(turn_state(&turn(&s, "after restart").await?), "delivered");
    assert_eq!(refreshes(&authority), 2);
    let rotated = saved(&s)?;
    let both = rotated["access_token"] != old["access_token"]
        && rotated["refresh_token"] != old["refresh_token"];
    assert!(both, "both tokens rotated");

    s.restart().await?;
    assert_eq!(turn_state(&turn(&s, "restart again").await?), "delivered");
    assert_eq!(refreshes(&authority), 2);

    let held = saved(&s)?;
    assert_eq!(sign_out(&s).await?["revoked"], true);
    let seen = authority.seen();
    let revokes: Vec<_> = seen.iter().filter(|r| r.path == "legacy_revoke").collect();
    assert_eq!(revokes.len(), 1);
    let revoke = &revokes[0].params;
    let matches = held["refresh_token"].as_str() == Some(revoke["token"].as_str());
    assert!(matches, "revoked token");
    let matches = held["client_id"].as_str() == Some(revoke["client_id"].as_str());
    assert!(matches, "revoked client");
    assert_eq!(revoke["token_type_hint"], "refresh_token");
    assert!(!seen.iter().any(|r| r.path == "revoke"));
    let cleared = saved(&s)?;
    assert!(cleared["access_token"].is_null() && cleared["refresh_token"].is_null());
    assert_eq!(account(&s).await?["status"], "sign_in_required");

    let done = sign_in(&s, &authority, legacy).await?;
    assert_eq!(done["status"], "completed");
    authority.refuse_legacy_refresh(true);
    expire_saved(&s)?;
    let failed = turn(&s, "after revocation").await?;
    assert_eq!(turn_state(&failed), "failed");
    assert!(failed.to_string().contains("chatgpt_sign_in_required"));
    assert_eq!(account(&s).await?["status"], "sign_in_required");
    s.finish().await
}

#[tokio::test]
async fn leg_replacement_keeps_live_sign_in_until_success() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let authority = FakeChatGptAuthority::start().await?;
    let s = started(setup("LEG-REPLACE", &authority, 0)?, &authority).await?;
    let legacy = json!({"kind":"legacy"});
    let done = sign_in(&s, &authority, json!({})).await?;
    assert_eq!(done["status"], "completed");
    let official = credential_bytes(&s)?;
    let old = saved(&s)?;

    let flow = start(&s, legacy.clone()).await?;
    cancel(&s, &flow).await?;
    assert!(credential_bytes(&s)? == official, "cancel changed the file");
    authority.refuse_legacy_exchange(true);
    let failed = sign_in(&s, &authority, legacy.clone()).await?;
    assert_eq!(failed["status"], "failed");
    assert!(
        credential_bytes(&s)? == official,
        "failure changed the file"
    );
    authority.refuse_legacy_exchange(false);
    let done = sign_in(&s, &authority, legacy.clone()).await?;
    assert_eq!(done["status"], "completed");
    assert_eq!(saved(&s)?["sign_in"], "legacy");
    let text = String::from_utf8(credential_bytes(&s)?).unwrap();
    let left = ["access_token", "refresh_token"]
        .iter()
        .any(|key| text.contains(old[*key].as_str().unwrap()));
    assert!(!left, "an official token was kept");

    let pending = start(&s, legacy).await?;
    assert_eq!(pending["status"], "pending");
    let fresh = start(&s, json!({})).await?;
    assert_ne!(fresh["flow_id"], pending["flow_id"]);
    assert_eq!(fresh["status"], "pending");
    let url = url::Url::parse(fresh["auth_url"].as_str().unwrap()).unwrap();
    assert_eq!(url.path(), "/api/accounts/authorize");

    let live = credential_bytes(&s)?;
    authority.refuse(Some(Refusal::Token));
    let failed = sign_in(&s, &authority, json!({"force":true})).await?;
    assert_eq!(failed["status"], "failed");
    assert!(credential_bytes(&s)? == live, "failure changed the file");
    authority.refuse(None);
    let done = sign_in(&s, &authority, json!({"force":true})).await?;
    assert_eq!(done["status"], "completed");
    let raw = saved(&s)?;
    assert!(raw.get("sign_in").is_none() && raw.get("account_id").is_none());
    assert_eq!(turn_state(&turn(&s, "official again").await?), "delivered");
    let last = s.provider()?.requests().pop().unwrap();
    assert!(
        last["tools"]
            .as_array()
            .is_some_and(|tools| tools.iter().any(|tool| tool["type"] == "namespace"))
    );
    s.finish().await
}

#[tokio::test]
async fn leg_old_files_are_never_used() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let authority = FakeChatGptAuthority::start().await?;
    let setup = setup("LEG-OLD-FILES", &authority, 0)?;
    let files = [
        setup.sandbox.data.join("auth/openai-codex.json"),
        setup.sandbox.home.join(".codex/auth.json"),
    ];
    let original = b"{\"accessToken\":\"old-secret\",\"tokens\":{\"access_token\":\"old-secret\"}}";
    for path in &files {
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(path, original)?;
    }
    let s = started(setup, &authority).await?;
    let view = account(&s).await?;
    assert_eq!(view["status"], "legacy_sign_in_required");
    assert!(view.get("sign_in").is_none());
    let failed = turn(&s, "use an old file").await?;
    assert_eq!(turn_state(&failed), "failed");
    assert!(failed.to_string().contains("chatgpt_sign_in_required"));
    assert_eq!(s.provider()?.requests(), [] as [Value; 0]);
    assert!(authority.seen().is_empty());
    for path in &files {
        assert!(std::fs::read(path)? == original, "an old file changed");
    }
    s.finish().await
}

#[tokio::test]
async fn leg_other_computer_is_refused() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        Path::new("/usr/sbin/sshd").exists(),
        "Requires a local sshd"
    );
    let authority = FakeChatGptAuthority::start().await?;
    let Deployed {
        s,
        remote,
        sshd,
        files,
        api,
        id,
        ..
    } = deployed(
        "LEG-REMOTE",
        &[("BUTLER_CHATGPT_AUTH_ISSUER", &authority.issuer)],
    )
    .await?;
    let path = format!("/computers/{id}/oauth/start");
    let refused = api
        .send(Method::POST, &path, Some(json!({"kind":"legacy"})), &[])
        .await?;
    assert_eq!(refused.data()["status"], "failed", "{}", refused.text);
    assert_eq!(refused.data()["error"], "legacy_sign_in_unavailable");
    assert!(authority.seen().is_empty());
    drop((remote, sshd, files));
    s.finish().await
}

#[tokio::test]
async fn leg_busy_port_is_named() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let authority = FakeChatGptAuthority::start().await?;
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    let setup =
        setup("LEG-BUSY", &authority, 0)?.env("BUTLER_CHATGPT_OAUTH_PORT", port.to_string());
    let s = started(setup, &authority).await?;
    let legacy = json!({"kind":"legacy"});
    let flow = start(&s, legacy.clone()).await?;
    assert_eq!(flow["status"], "failed");
    assert_eq!(flow["error"], "oauth_callback_port_unavailable");
    drop(listener);
    let flow = start(&s, legacy).await?;
    assert_eq!(flow["status"], "pending");
    cancel(&s, &flow).await?;
    s.finish().await
}

#[tokio::test]
async fn leg_default_port_is_the_registered_one() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let authority = FakeChatGptAuthority::start().await?;
    let setup = registered_port_setup("LEG-PORT", &authority, 0)?;
    let s = started(setup, &authority).await?;
    let flow = start(&s, json!({"kind":"legacy"})).await?;
    // The port is shared by the whole machine: another program may hold it.
    if flow["status"] == "pending" {
        assert_eq!(flow["redirect_uri"], "http://localhost:1455/auth/callback");
        cancel(&s, &flow).await?;
    } else {
        assert_eq!(flow["status"], "failed");
        assert_eq!(flow["error"], "oauth_callback_port_unavailable");
    }
    s.finish().await
}

async fn command(launch: &Launch, args: &[&str]) -> Result<Value, HarnessError> {
    let mut command = tokio::process::Command::from(launch.command());
    let output = command.args(args).output().await?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(serde_json::from_slice::<Value>(&output.stdout)?["data"].clone())
}
fn spawn_login(launch: &Launch, flags: &[&str]) -> Result<tokio::process::Child, HarnessError> {
    let mut command = tokio::process::Command::from(launch.command());
    Ok(command
        .args(["auth", "login", "--data", launch.data.to_str().unwrap()])
        .args(flags)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?)
}
async fn line<R: tokio::io::AsyncBufRead + Unpin>(
    lines: &mut tokio::io::Lines<R>,
) -> Result<String, HarnessError> {
    Ok(
        tokio::time::timeout(std::time::Duration::from_secs(20), lines.next_line())
            .await
            .map_err(|_| butler_e2e::e2e::harness_error("CLI output timeout"))??
            .unwrap(),
    )
}

#[tokio::test]
async fn leg_cli_login_status_logout() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let authority = FakeChatGptAuthority::start().await?;
    let mut setup = Setup::new("LEG-CLI")?;
    let mut launch = Launch::new(&setup.sandbox)?;
    launch.set_env("BUTLER_CHATGPT_AUTH_ISSUER", &authority.issuer);
    launch.set_env("BUTLER_CHATGPT_OAUTH_PORT", "0");
    launch.set_env("BUTLER_OAUTH_NO_BROWSER", "1");

    let mut child = spawn_login(&launch, &["--legacy"])?;
    let mut stdout = BufReader::new(child.stdout.take().unwrap()).lines();
    let url = line(&mut stdout).await?;
    assert_eq!(url::Url::parse(&url).unwrap().path(), "/oauth/authorize");
    assert_eq!(authority.browser(&json!({"auth_url":url})).await?.0, 200);
    assert!(line(&mut stdout).await?.contains("e2e-user@example.com"));
    let mut errors = String::new();
    let mut stderr = child.stderr.take().unwrap();
    stderr.read_to_string(&mut errors).await?;
    assert!(child.wait().await?.success());
    assert!(!errors.contains("butler auth login --legacy"));

    let status = command(&launch, &["auth", "status", "--json"]).await?;
    assert_eq!(status["mode"], "chatgpt_plan");
    assert_eq!(status["sign_in"], "legacy");
    let logout = command(&launch, &["auth", "logout", "--yes", "--json"]).await?;
    assert_eq!(logout["revoked"], true);

    let mut child = spawn_login(&launch, &[])?;
    let mut stdout = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut stderr = BufReader::new(child.stderr.take().unwrap()).lines();
    assert!(line(&mut stdout).await?.starts_with(&authority.issuer));
    assert!(
        line(&mut stderr)
            .await?
            .contains("butler auth login --legacy")
    );
    child.kill().await?;
    assert!(stdout.next_line().await?.is_none());
    setup.sandbox.mark_success();
    Ok(())
}
