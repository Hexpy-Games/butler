//! CLA-01, CLA-02, CLA-03, CLA-04: external Claude CLI runner on Butler's external loop.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "E2E assertions")]

use std::{path::PathBuf, time::Duration};

use butler_e2e::e2e::{
    HarnessError,
    config::ModelChoice,
    gateway::turn_state,
    nonce,
    scenario::{Access, Setup},
};
use serde_json::json;

fn claude_model() -> ModelChoice {
    ModelChoice {
        model: "claude-subscription/sonnet".into(),
        effort: Some("medium".into()),
    }
}

fn fake_claude_bin() -> Result<PathBuf, HarnessError> {
    butler_e2e::e2e::binary::fixture_binary("fake_claude")
}

/// CLA-01: read-only tier hides Butler file/command tools, exposes `permission`, denies Bash via hook.
#[tokio::test]
async fn cla_01_read_only_surface_and_hook_deny() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = Setup::new("CLA-01")?
        .without_credential()
        .model(claude_model());
    let script_path = setup.sandbox.home.join("fake-claude-script.json");
    let log_path = setup.sandbox.home.join("fake-claude-log.txt");
    std::fs::write(
        &script_path,
        json!([[
            { "list": true },
            { "hook": { "tool_name": "Bash", "tool_input": { "command": "touch x" } } },
            { "say": "done" }
        ]])
        .to_string(),
    )?;
    let s = setup
        .env("BUTLER_CLAUDE_BIN", fake_claude_bin()?.to_string_lossy())
        .env("FAKE_CLAUDE_SCRIPT", script_path.to_string_lossy())
        .env("FAKE_CLAUDE_LOG", log_path.to_string_lossy())
        .start()
        .await?;
    s.patch_settings(json!({ "access_mode": "read_only" }), "read_only")
        .await?;
    let turn_id = s.gw.say_turn("general", "Run touch x").await?;
    let turn =
        s.gw.wait_terminal("general", &turn_id, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}\n{}", s.agent.logs());
    let messages = s.gw.messages("general").await?;
    let assistant = messages
        .iter()
        .find(|m| m["turn_id"] == turn_id && m["role"] == "assistant")
        .expect("assistant message");
    assert_eq!(assistant["text"], "done");
    let log_text = std::fs::read_to_string(&log_path)?;
    let tools_line = log_text
        .lines()
        .find(|line| line.starts_with("tools="))
        .expect("tools line in fake claude log");
    let tool_names: Vec<&str> = tools_line
        .trim_start_matches("tools=")
        .split(',')
        .filter(|name| !name.is_empty())
        .collect();
    assert!(!tool_names.contains(&"run_command"), "{tools_line}");
    assert!(!tool_names.contains(&"write_file"), "{tools_line}");
    assert!(tool_names.contains(&"permission"), "{tools_line}");
    assert!(log_text.contains("decision=deny"), "log: {log_text}");
    s.finish().await
}

/// CLA-02: Auto mode suspends on unsandboxed Bash hook, approves, resumes with `--resume`, allows one-shot call.
#[tokio::test]
async fn cla_02_auto_suspend_approve_resume() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = Setup::new("CLA-02")?
        .access(Access::Auto)
        .without_credential()
        .model(claude_model());
    let script_path = setup.sandbox.home.join("fake-claude-script.json");
    let log_path = setup.sandbox.home.join("fake-claude-log.txt");
    std::fs::write(
        &script_path,
        json!([
            [
                { "hook": { "tool_name": "Bash", "tool_input": { "command": "touch cla02-marker" } } },
                { "say": "should-not-deliver" }
            ],
            [
                { "hook": { "tool_name": "Bash", "tool_input": { "command": "touch cla02-marker" } } },
                { "say": "ok" }
            ]
        ])
        .to_string(),
    )?;
    let s = setup
        .env("BUTLER_CLAUDE_BIN", fake_claude_bin()?.to_string_lossy())
        .env("FAKE_CLAUDE_SCRIPT", script_path.to_string_lossy())
        .env("FAKE_CLAUDE_LOG", log_path.to_string_lossy())
        .start()
        .await?;
    let turn_id = super::access_tiers::paused(&s, "general", "Run touch cla02-marker").await?;
    let cards = s.gw.approval_requests("general").await?;
    assert_eq!(cards.len(), 1, "{cards:?}");
    super::access_tiers::approve(&s, "general", "allow", None).await?;
    super::access_tiers::delivered(&s, "general", &turn_id).await?;
    let log_text = std::fs::read_to_string(&log_path)?;
    assert!(
        log_text.contains("argv_resume=fake-session-1"),
        "log: {log_text}"
    );
    assert!(log_text.contains("decision=allow"), "log: {log_text}");
    let messages = s.gw.messages("general").await?;
    let assistant = messages
        .iter()
        .find(|m| m["turn_id"] == turn_id && m["role"] == "assistant")
        .expect("assistant message");
    assert_eq!(assistant["text"], "ok");
    s.finish().await
}

/// CLA-03: full access allows Read hook on a seeded file and delivers the reply.
#[tokio::test]
async fn cla_03_full_access_read_hook_allow() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let secret = nonce();
    let setup = Setup::new("CLA-03")?
        .access(Access::FullAccess)
        .without_credential()
        .model(claude_model());
    let seeded = setup.sandbox.chat_folder("general")?.join("seed.txt");
    std::fs::write(&seeded, format!("claude-seed-{secret}"))?;
    let script_path = setup.sandbox.home.join("fake-claude-script.json");
    let log_path = setup.sandbox.home.join("fake-claude-log.txt");
    std::fs::write(
        &script_path,
        json!([[
            { "hook": { "tool_name": "Read", "tool_input": { "file_path": seeded.to_string_lossy() } } },
            { "say": "read" }
        ]])
        .to_string(),
    )?;
    let s = setup
        .env("BUTLER_CLAUDE_BIN", fake_claude_bin()?.to_string_lossy())
        .env("FAKE_CLAUDE_SCRIPT", script_path.to_string_lossy())
        .env("FAKE_CLAUDE_LOG", log_path.to_string_lossy())
        .start()
        .await?;
    let turn_id = s.gw.say_turn("general", "Read seed.txt").await?;
    let turn =
        s.gw.wait_terminal("general", &turn_id, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}\n{}", s.agent.logs());
    let log_text = std::fs::read_to_string(&log_path)?;
    assert!(log_text.contains("decision=allow"), "log: {log_text}");
    let messages = s.gw.messages("general").await?;
    let assistant = messages
        .iter()
        .find(|m| m["turn_id"] == turn_id && m["role"] == "assistant")
        .expect("assistant message");
    assert_eq!(assistant["text"], "read");
    s.finish().await
}

/// PLM-06: in plan mode the CLI's own Edit, Write and Bash are refused, also
/// under full access, with no card and no change.
#[tokio::test]
async fn plm_06_plan_mode_denies_the_clis_own_changes() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = Setup::new("PLM-06")?
        .access(Access::FullAccess)
        .without_credential()
        .model(claude_model());
    let folder = setup.sandbox.chat_folder("general")?;
    let seeded = folder.join("seed.txt");
    std::fs::write(&seeded, "seed")?;
    let written = folder.join("written.txt");
    let touched = folder.join("touched.txt");
    let script_path = setup.sandbox.home.join("fake-claude-script.json");
    let log_path = setup.sandbox.home.join("fake-claude-log.txt");
    std::fs::write(
        &script_path,
        json!([[
            { "hook": { "tool_name": "Edit", "tool_input": {
                "file_path": seeded.to_string_lossy(), "old_string": "seed", "new_string": "changed" } } },
            { "hook": { "tool_name": "Write", "tool_input": {
                "file_path": written.to_string_lossy(), "content": "changed" } } },
            { "hook": { "tool_name": "Bash", "tool_input": {
                "command": format!("touch '{}'", touched.display()) } } },
            { "hook": { "tool_name": "ToolSearch", "tool_input": { "query": "select:Read" } } },
            { "say": "proposal" }
        ]])
        .to_string(),
    )?;
    let s = setup
        .env("BUTLER_CLAUDE_BIN", fake_claude_bin()?.to_string_lossy())
        .env("FAKE_CLAUDE_SCRIPT", script_path.to_string_lossy())
        .env("FAKE_CLAUDE_LOG", log_path.to_string_lossy())
        .start()
        .await?;
    let controls =
        s.gw.patch("/sessions/general/controls", json!({"plan_mode":true}))
            .await?;
    assert_eq!(controls.status, 200, "{}", controls.text);
    let turn_id = s.gw.say_turn("general", "Change the files").await?;
    let turn =
        s.gw.wait_turn(
            "general",
            &turn_id,
            &["waiting_for_form", "failed", "delivered"],
            Duration::from_secs(30),
        )
        .await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}\n{}", s.agent.logs());
    let cards = s.gw.approval_requests("general").await?;
    assert!(cards.is_empty(), "{cards:?}");
    let log_text = std::fs::read_to_string(&log_path)?;
    assert_eq!(
        log_text.matches("decision=deny").count(),
        3,
        "log: {log_text}"
    );
    assert_eq!(
        log_text.matches("decision=allow").count(),
        1,
        "log: {log_text}"
    );
    assert_eq!(std::fs::read_to_string(&seeded)?, "seed");
    assert!(!written.exists() && !touched.exists());
    s.finish().await
}

/// CLA-04: a Claude CLI that only the login shell's PATH reaches is found by
/// 다시 확인 (the refresh action) after the profile changes, and the turn
/// launches that same file.
#[tokio::test]
async fn cla_04_login_shell_path_finds_claude() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        butler_platform::login_path::READS_LOGIN_SHELL,
        "no login shell PATH on this host"
    );
    let setup = Setup::new("CLA-04")?
        .without_credential()
        .model(claude_model());
    let home = setup.sandbox.home.clone();
    let login_bin = home.join("login-bin");
    std::fs::create_dir(&login_bin)?;
    std::fs::copy(fake_claude_bin()?, login_bin.join("claude"))?;
    let shell = home.join("fake-login-shell");
    std::fs::write(
        &shell,
        "#!/bin/sh\necho 'profile noise'\nexec /bin/sh -c \"$4\"\n",
    )?;
    butler_platform::launcher::mark_executable(&shell).unwrap_or(Ok(()))?;
    let script_path = home.join("fake-claude-script.json");
    let log_path = home.join("fake-claude-log.txt");
    std::fs::write(&script_path, json!([[{ "say": "done" }]]).to_string())?;
    let s = setup
        .env("SHELL", shell.to_string_lossy())
        .env("FAKE_CLAUDE_SCRIPT", script_path.to_string_lossy())
        .env("FAKE_CLAUDE_LOG", log_path.to_string_lossy())
        .start()
        .await?;
    let claude_status = |view: &serde_json::Value| {
        view["clis"]
            .as_array()
            .expect("external CLIs")
            .iter()
            .find(|cli| cli["id"] == "claude-subscription")
            .expect("Claude CLI")["status"]
            .clone()
    };
    let first = s.gw.get("/setup/external-clis").await?;
    let first = first.data();
    assert_eq!(claude_status(first), "not_installed", "{first}");
    std::fs::write(
        &shell,
        format!(
            "#!/bin/sh\necho 'profile noise'\nPATH=\"{}:$PATH\"; export PATH\nexec /bin/sh -c \"$4\"\n",
            login_bin.display()
        ),
    )?;
    let cached = s.gw.get("/setup/external-clis").await?;
    let cached = cached.data();
    assert_eq!(claude_status(cached), "not_installed", "{cached}");
    let refreshed = s.gw.post("/setup/external-clis/refresh", json!({})).await?;
    let refreshed = refreshed.data();
    assert_eq!(claude_status(refreshed), "ready", "{refreshed}");
    let turn_id = s.gw.say_turn("general", "Say done").await?;
    let turn =
        s.gw.wait_terminal("general", &turn_id, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}\n{}", s.agent.logs());
    let messages = s.gw.messages("general").await?;
    let assistant = messages
        .iter()
        .find(|m| m["turn_id"] == turn_id && m["role"] == "assistant")
        .expect("assistant message");
    assert_eq!(assistant["text"], "done");
    s.finish().await
}
