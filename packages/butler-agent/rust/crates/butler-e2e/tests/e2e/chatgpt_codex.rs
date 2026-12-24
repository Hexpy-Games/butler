//! The older ChatGPT sign-in (the Codex method) through public routes, using only a local authority.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
use super::chatgpt_sign_in::{account, settle, start};
use super::computer_account::{Deployed, deployed};
use super::gateway_pairing::support::helpers::admin;
use super::setup_oauth::auth_param;
use butler_e2e::e2e::{
    HarnessError,
    fake_chatgpt::FakeChatGptAuthority,
    gateway::turn_state,
    provider::Script,
    scenario::{Scenario, Setup},
};
use reqwest::Method;
use serde_json::{Value, json};
use std::path::Path;

/// The second model of the scenarios; the first is the scenario's own.
const SECOND: &str = "openai/gpt-6-astra";

fn setup(id: &str, authority: &FakeChatGptAuthority, rounds: usize) -> Result<Setup, HarnessError> {
    Ok(registered_port_setup(id, authority, rounds)?.env("BUTLER_CHATGPT_CODEX_OAUTH_PORT", "0"))
}
/// Leaves the Codex callback on its registered port.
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
            final_text: "codex reply".into(),
        })
        .env("BUTLER_CHATGPT_AUTH_ISSUER", &authority.issuer)
        .env("BUTLER_CHATGPT_OAUTH_PORT", "0"))
}
async fn started(setup: Setup, authority: &FakeChatGptAuthority) -> Result<Scenario, HarnessError> {
    let s = setup.start().await?;
    s.provider()?.chatgpt_authority(&authority.issuer);
    s.gw.patch(
        "/sessions/general",
        json!({"title":"Sign-in method verification"}),
    )
    .await?;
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
    let done = settle(s, &flow).await?;
    assert_eq!(done["status"], "completed", "{done}");
    Ok(done)
}
fn codex() -> Value {
    json!({"kind":"codex"})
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
/// Answers the flow's callback as a browser that declined.
async fn deny(s: &Scenario, flow: &Value) -> Result<(), HarnessError> {
    let redirect = flow["redirect_uri"].as_str().unwrap();
    let state = auth_param(flow, "state");
    reqwest::get(format!("{redirect}?state={state}&error=access_denied")).await?;
    let failed = settle(s, flow).await?;
    assert_eq!(failed["status"], "failed", "{failed}");
    assert_eq!(failed["error"], "oauth_denied");
    Ok(())
}
async fn codex_account(s: &Scenario) -> Result<Value, HarnessError> {
    let reply = s.gw.get("/setup/chatgpt-codex-account").await?;
    Ok(reply.data().clone())
}
async fn sign_out(s: &Scenario, route: &str) -> Result<(), HarnessError> {
    let path = format!("/setup/{route}/sign-out");
    let reply = s.gw.post(&path, json!({})).await?;
    assert_eq!(reply.data()["revoked"], true, "{}", reply.text);
    Ok(())
}
async fn register(s: &Scenario, model: &str, auth_type: &str) -> Result<(), HarnessError> {
    let reply =
        s.gw.post(
            "/model-catalog/registered-models",
            json!({"provider_id":"openai", "model_id":model, "auth_type":auth_type}),
        )
        .await?;
    assert!(reply.status < 300, "{}", reply.text);
    Ok(())
}
async fn use_model(s: &Scenario, model: &str) -> Result<(), HarnessError> {
    let reply =
        s.gw.patch("/sessions/general/controls", json!({"model":model}))
            .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    Ok(())
}
async fn turn(s: &Scenario, text: &str) -> Result<Value, HarnessError> {
    Ok(s.turn("general", text).await?.1)
}
/// The latest provider request, checked to be for `model`. The provider
/// stub holds each route to its own wire shape: only the official one groups
/// function tools in namespaces, and it refuses a Codex token.
fn sent(s: &Scenario, model: &str, official: bool) -> Result<Value, HarnessError> {
    let last = s.provider()?.requests().pop().unwrap();
    assert_eq!(last["model"], model.trim_start_matches("openai/"));
    let namespaced = last["tools"]
        .as_array()
        .is_some_and(|tools| tools.iter().any(|tool| tool["type"] == "namespace"));
    assert_eq!(namespaced, official, "route of {model}");
    Ok(last)
}
fn bytes(s: &Scenario, file: &str) -> Result<Vec<u8>, HarnessError> {
    Ok(std::fs::read(s.sandbox.data.join("auth").join(file))?)
}
fn saved_codex(s: &Scenario) -> Result<Value, HarnessError> {
    Ok(serde_json::from_slice(&bytes(s, "chatgpt-codex.json")?)?)
}
fn expire_saved(s: &Scenario) -> Result<(), HarnessError> {
    let mut raw = saved_codex(s)?;
    raw["expires_at"] = (chrono::Utc::now().timestamp_millis() - 1_000).into();
    butler_platform::secure_fs::replace_private(
        &s.sandbox.data.join("auth/chatgpt-codex.json"),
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
        .filter(|r| r.path == "codex_token")
        .filter(|r| {
            r.params
                .get("grant_type")
                .is_some_and(|g| g == "refresh_token")
        })
        .count()
}

#[tokio::test]
async fn cdx_both_sign_ins_side_by_side() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let authority = FakeChatGptAuthority::start().await?;
    let s = started(setup("CDX-BOTH", &authority, 1)?, &authority).await?;
    let first = s.model.model.clone();
    crate::outbound_http_support::logging(&s, "full").await?;
    sign_in(&s, &authority, json!({})).await?;
    let official = bytes(&s, "chatgpt.json")?;
    sign_in(&s, &authority, codex()).await?;
    assert!(bytes(&s, "chatgpt.json")? == official, "official changed");
    assert_eq!(codex_account(&s).await?["status"], "signed_in");
    assert_eq!(saved_codex(&s)?["account_id"], "e2e-account");
    let seen = authority.seen();
    let params = |path: &str| &seen.iter().find(|r| r.path == path).unwrap().params;
    let verifier = params("codex_token")["code_verifier"].clone();
    let challenge = &params("codex_authorize")["code_challenge"];
    let matches = butler_models::models::pkce_challenge(&verifier) == *challenge;
    assert!(matches, "PKCE challenge");

    register(&s, &first, "chatgpt_oauth").await?;
    register(&s, SECOND, "chatgpt_codex").await?;
    assert_eq!(turn_state(&turn(&s, "read the file").await?), "delivered");
    let last = sent(&s, &first, true)?;
    assert!(last.to_string().contains("function_call_output"));
    use_model(&s, SECOND).await?;
    assert_eq!(turn_state(&turn(&s, "read it again").await?), "delivered");
    sent(&s, SECOND, false)?;
    let listed = admin(&s)
        .send(Method::GET, "/security/oauth", None, &[])
        .await?;
    let ids: Vec<_> = listed.data()["credentials"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].clone())
        .collect();
    assert_eq!(ids, [json!("chatgpt"), json!("chatgpt-codex")]);

    sign_out(&s, "chatgpt-codex-account").await?;
    assert!(bytes(&s, "chatgpt.json")? == official, "official changed");
    let count = s.provider()?.request_count();
    let failed = turn(&s, "signed out of codex").await?;
    assert_eq!(turn_state(&failed), "failed");
    assert!(
        failed
            .to_string()
            .contains("chatgpt_codex_sign_in_required")
    );
    let second = SECOND.trim_start_matches("openai/");
    let since = s.provider()?.requests_since(count);
    assert!(since.iter().all(|request| request["model"] != second));
    use_model(&s, &first).await?;
    assert_eq!(turn_state(&turn(&s, "official still").await?), "delivered");
    sent(&s, &first, true)?;

    sign_in(&s, &authority, codex()).await?;
    let kept = bytes(&s, "chatgpt-codex.json")?;
    sign_out(&s, "chatgpt-account").await?;
    assert!(bytes(&s, "chatgpt-codex.json")? == kept, "codex changed");
    use_model(&s, SECOND).await?;
    assert_eq!(turn_state(&turn(&s, "codex still").await?), "delivered");
    sent(&s, SECOND, false)?;

    let mut shown = vec![s.agent.logs()];
    for path in [
        "/logs?category=http.client&limit=1000",
        "/setup/chatgpt-account",
        "/setup/chatgpt-codex-account",
        "/model-catalog",
    ] {
        shown.push(s.gw.get(path).await?.text);
    }
    shown.push(listed.text);
    let mut secrets = authority.issued();
    secrets.push(verifier);
    for secret in &secrets {
        let leaked = shown.iter().any(|text| text.contains(secret.as_str()));
        assert!(!leaked, "a sign-in secret was shown");
    }
    s.finish().await
}

#[tokio::test]
async fn cdx_model_changes_method_only_by_registration() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let authority = FakeChatGptAuthority::start().await?;
    let s = started(setup("CDX-METHOD", &authority, 0)?, &authority).await?;
    let model = s.model.model.clone();
    sign_in(&s, &authority, json!({})).await?;
    sign_in(&s, &authority, codex()).await?;
    for (auth_type, official) in [("chatgpt_oauth", true), ("chatgpt_codex", false)] {
        register(&s, &model, auth_type).await?;
        let catalog = s.gw.get("/model-catalog").await?;
        let entries: Vec<_> = catalog.data()["registered_models"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["model_ref"] == model.as_str())
            .collect();
        assert_eq!(entries.len(), 1, "{}", catalog.text);
        assert_eq!(entries[0]["auth_type"], auth_type);
        assert_eq!(entries[0]["availability"], "ready");
        assert_eq!(turn_state(&turn(&s, "which route").await?), "delivered");
        sent(&s, &model, official)?;
    }
    s.finish().await
}

#[tokio::test]
async fn cdx_refresh_survives_restart_and_sign_out() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let authority = FakeChatGptAuthority::start().await?;
    let mut s = started(setup("CDX-REFRESH", &authority, 0)?, &authority).await?;
    sign_in(&s, &authority, json!({})).await?;
    let official = bytes(&s, "chatgpt.json")?;
    sign_in(&s, &authority, codex()).await?;
    register(&s, &s.model.model, "chatgpt_codex").await?;
    authority.expire_codex_access();
    assert_eq!(turn_state(&turn(&s, "after expiry").await?), "delivered");
    assert_eq!(refreshes(&authority), 1);

    s.agent.terminate().await?;
    expire_saved(&s)?;
    let old = saved_codex(&s)?;
    s.gw = s.agent.start_again().await?;
    // The memory job the stop interrupted may use the token first: one refresh serves both.
    assert_eq!(turn_state(&turn(&s, "after restart").await?), "delivered");
    assert_eq!(refreshes(&authority), 2);
    let rotated = saved_codex(&s)?;
    let both = rotated["access_token"] != old["access_token"]
        && rotated["refresh_token"] != old["refresh_token"];
    assert!(both, "both tokens rotated");

    s.restart().await?;
    assert_eq!(turn_state(&turn(&s, "restart again").await?), "delivered");
    assert_eq!(refreshes(&authority), 2);

    let held = saved_codex(&s)?;
    sign_out(&s, "chatgpt-codex-account").await?;
    let seen = authority.seen();
    let revokes: Vec<_> = seen.iter().filter(|r| r.path == "codex_revoke").collect();
    assert_eq!(revokes.len(), 1);
    let revoke = &revokes[0].params;
    let matches = held["refresh_token"].as_str() == Some(revoke["token"].as_str());
    assert!(matches, "revoked token");
    let matches = held["client_id"].as_str() == Some(revoke["client_id"].as_str());
    assert!(matches, "revoked client");
    assert_eq!(revoke["token_type_hint"], "refresh_token");
    assert!(!seen.iter().any(|r| r.path == "revoke"));
    let cleared = saved_codex(&s)?;
    assert!(cleared["access_token"].is_null() && cleared["refresh_token"].is_null());
    assert_eq!(codex_account(&s).await?["status"], "sign_in_required");

    sign_in(&s, &authority, codex()).await?;
    authority.refuse_codex_refresh(true);
    expire_saved(&s)?;
    let failed = turn(&s, "after revocation").await?;
    assert_eq!(turn_state(&failed), "failed");
    assert!(
        failed
            .to_string()
            .contains("chatgpt_codex_sign_in_required")
    );
    assert_eq!(codex_account(&s).await?["status"], "sign_in_required");
    assert!(bytes(&s, "chatgpt.json")? == official, "official changed");
    s.finish().await
}

#[tokio::test]
async fn cdx_flows_do_not_cancel_each_other() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let authority = FakeChatGptAuthority::start().await?;
    let s = started(setup("CDX-FLOWS", &authority, 0)?, &authority).await?;
    for (held, other) in [(json!({}), codex()), (codex(), json!({}))] {
        let held = start(&s, held).await?;
        assert_eq!(held["status"], "pending");
        let cancelled = start(&s, other.clone()).await?;
        assert_eq!(cancelled["status"], "pending");
        assert_eq!(flow_now(&s, &held).await?["status"], "pending");
        cancel(&s, &cancelled).await?;
        assert_eq!(flow_now(&s, &held).await?["status"], "pending");
        let denied = start(&s, other.clone()).await?;
        deny(&s, &denied).await?;
        assert_eq!(flow_now(&s, &held).await?["status"], "pending");
        sign_in(&s, &authority, other).await?;
        assert_eq!(flow_now(&s, &held).await?["status"], "pending");
        cancel(&s, &held).await?;
    }
    s.finish().await
}

#[tokio::test]
async fn cdx_failed_attempt_keeps_the_saved_sign_in() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let authority = FakeChatGptAuthority::start().await?;
    let s = started(setup("CDX-FAILED", &authority, 0)?, &authority).await?;
    sign_in(&s, &authority, json!({})).await?;
    let official = bytes(&s, "chatgpt.json")?;
    sign_in(&s, &authority, codex()).await?;
    let live = bytes(&s, "chatgpt-codex.json")?;

    let flow = start(&s, codex()).await?;
    cancel(&s, &flow).await?;
    let flow = start(&s, codex()).await?;
    deny(&s, &flow).await?;
    authority.refuse_codex_exchange(true);
    let flow = start(&s, codex()).await?;
    authority.browser(&flow).await?;
    assert_eq!(settle(&s, &flow).await?["status"], "failed");
    authority.refuse_codex_exchange(false);
    authority.omit_codex_account(true);
    let flow = start(&s, codex()).await?;
    authority.browser(&flow).await?;
    let failed = settle(&s, &flow).await?;
    assert_eq!(failed["status"], "failed");
    assert_eq!(failed["error"], "oauth_exchange_incomplete");
    authority.omit_codex_account(false);
    assert!(bytes(&s, "chatgpt-codex.json")? == live, "file changed");
    assert_eq!(codex_account(&s).await?["status"], "signed_in");
    register(&s, &s.model.model, "chatgpt_codex").await?;
    assert_eq!(turn_state(&turn(&s, "still signed in").await?), "delivered");
    assert!(bytes(&s, "chatgpt.json")? == official, "official changed");
    s.finish().await
}

#[tokio::test]
async fn cdx_old_files_are_never_used() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let authority = FakeChatGptAuthority::start().await?;
    let setup = setup("CDX-OLD-FILES", &authority, 0)?;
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
    assert_eq!(codex_account(&s).await?["status"], "signed_out");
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
async fn cdx_other_computer_is_refused() -> Result<(), HarnessError> {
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
        "CDX-REMOTE",
        &[("BUTLER_CHATGPT_AUTH_ISSUER", &authority.issuer)],
    )
    .await?;
    let path = format!("/computers/{id}/oauth/start");
    let refused = api.send(Method::POST, &path, Some(codex()), &[]).await?;
    assert_eq!(refused.data()["status"], "failed", "{}", refused.text);
    assert_eq!(refused.data()["error"], "codex_sign_in_unavailable");
    assert!(authority.seen().is_empty());
    drop((remote, sshd, files));
    s.finish().await
}

#[tokio::test]
async fn cdx_busy_port_is_named() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let authority = FakeChatGptAuthority::start().await?;
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    let setup =
        setup("CDX-BUSY", &authority, 0)?.env("BUTLER_CHATGPT_CODEX_OAUTH_PORT", port.to_string());
    let s = started(setup, &authority).await?;

    let flow = start(&s, codex()).await?;
    assert_eq!(flow["status"], "failed");
    assert_eq!(flow["error"], "oauth_callback_port_unavailable");
    drop(listener);
    let flow = start(&s, codex()).await?;
    assert_eq!(flow["status"], "pending");
    cancel(&s, &flow).await?;
    s.finish().await
}

#[tokio::test]
async fn cdx_default_port_is_the_registered_one() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let authority = FakeChatGptAuthority::start().await?;
    let setup = registered_port_setup("CDX-PORT", &authority, 0)?;
    let s = started(setup, &authority).await?;
    // Dropped at once: another program may hold the port.
    let free = std::net::TcpListener::bind(("127.0.0.1", 1455)).is_ok();
    let flow = start(&s, codex()).await?;
    if free {
        assert_eq!(flow["status"], "pending");
        assert_eq!(flow["redirect_uri"], "http://localhost:1455/auth/callback");
        cancel(&s, &flow).await?;
    } else {
        assert_eq!(flow["status"], "failed");
        assert_eq!(flow["error"], "oauth_callback_port_unavailable");
    }
    s.finish().await
}

mod cli;
