//! `butler auth login --legacy` and `logout --legacy`, beside the official commands.
use butler_e2e::e2e::{
    HarnessError, agent::Launch, fake_chatgpt::FakeChatGptAuthority, scenario::Setup,
};
use serde_json::{Value, json};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};

/// Runs a login, plays the browser and returns every stdout line.
async fn login(
    launch: &Launch,
    authority: &FakeChatGptAuthority,
    flags: &[&str],
) -> Result<Vec<String>, HarnessError> {
    let mut command = tokio::process::Command::from(launch.command());
    let mut child = command
        .args(["auth", "login", "--data", launch.data.to_str().unwrap()])
        .args(flags)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let mut stdout = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut lines = vec![line(&mut stdout).await?.unwrap()];
    assert_eq!(
        authority.browser(&json!({"auth_url":lines[0]})).await?.0,
        200
    );
    while let Some(next) = line(&mut stdout).await? {
        lines.push(next);
    }
    let mut errors = String::new();
    let mut stderr = child.stderr.take().unwrap();
    stderr.read_to_string(&mut errors).await?;
    assert!(child.wait().await?.success(), "{errors}");
    assert!(!errors.contains("--legacy"), "{errors}");
    Ok(lines)
}
async fn line<R: tokio::io::AsyncBufRead + Unpin>(
    lines: &mut tokio::io::Lines<R>,
) -> Result<Option<String>, HarnessError> {
    Ok(
        tokio::time::timeout(std::time::Duration::from_secs(20), lines.next_line())
            .await
            .map_err(|_| butler_e2e::e2e::harness_error("CLI output timeout"))??,
    )
}

#[tokio::test]
async fn cdx_cli_login_logout() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let authority = FakeChatGptAuthority::start().await?;
    let mut setup = Setup::new("CDX-CLI")?;
    let mut launch = Launch::new(&setup.sandbox)?;
    launch.set_env("BUTLER_CHATGPT_AUTH_ISSUER", &authority.issuer);
    launch.set_env(
        "BUTLER_CHATGPT_API_BASE_URL",
        format!("{}/v1", authority.issuer),
    );
    launch.set_env("BUTLER_CHATGPT_OAUTH_PORT", "0");
    launch.set_env("BUTLER_CHATGPT_CODEX_OAUTH_PORT", "0");
    launch.set_env("BUTLER_OAUTH_NO_BROWSER", "1");
    let official_file = setup.sandbox.data.join("auth/chatgpt.json");

    let lines = login(&launch, &authority, &[]).await?;
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with(&authority.issuer));
    assert_eq!(lines[1], "Signed in: e2e-user@example.com (plan on).");
    let official = std::fs::read(&official_file)?;

    let lines = login(&launch, &authority, &["--legacy"]).await?;
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(
        url::Url::parse(&lines[0]).unwrap().path(),
        "/oauth/authorize"
    );
    assert_eq!(
        lines[1],
        "Signed in with the legacy method: e2e-user@example.com. Choose it for a model in Settings."
    );

    let mut command = tokio::process::Command::from(launch.command());
    let output = command
        .args(["auth", "logout", "--legacy", "--yes", "--json"])
        .output()
        .await?;
    assert!(output.status.success());
    let reply: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(reply["data"]["revoked"], true);
    assert!(
        std::fs::read(&official_file)? == official,
        "official changed"
    );
    let codex: Value = serde_json::from_slice(&std::fs::read(
        setup.sandbox.data.join("auth/chatgpt-codex.json"),
    )?)?;
    assert!(codex["access_token"].is_null() && codex["refresh_token"].is_null());
    let seen = authority.seen();
    assert!(!seen.iter().any(|r| r.path == "revoke"));
    setup.sandbox.mark_success();
    Ok(())
}
