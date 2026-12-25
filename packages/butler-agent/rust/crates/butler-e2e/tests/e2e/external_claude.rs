//! CLA-01 to CLA-20 and PLM-06: external Claude CLI runner on Butler's external loop.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "E2E assertions")]

mod answers;
mod exit;
mod legacy;
mod tools;

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use butler_e2e::e2e::{
    HarnessError,
    binary::fixture_binary,
    config::ModelChoice,
    gateway::{tool_rows, turn_state},
    scenario::{Access, Scenario, Setup},
};
use butler_platform::secure_fs::canonicalize;
use serde_json::{Value, json};

fn claude_model() -> ModelChoice {
    ModelChoice {
        model: "claude-subscription/sonnet".into(),
        effort: Some("medium".into()),
    }
}

fn fake_claude_bin() -> Result<PathBuf, HarnessError> {
    fixture_binary("fake_claude")
}

/// Starts `setup` with the fake claude running `script`; returns the fake's log too.
async fn start_claude(setup: Setup, script: Value) -> Result<(Scenario, PathBuf), HarnessError> {
    let script_path = setup.sandbox.home.join("fake-claude-script.json");
    let log_path = setup.sandbox.home.join("fake-claude-log.txt");
    std::fs::write(&script_path, script.to_string())?;
    let s = setup
        .env("BUTLER_CLAUDE_BIN", fake_claude_bin()?.to_string_lossy())
        .env("FAKE_CLAUDE_SCRIPT", script_path.to_string_lossy())
        .env("FAKE_CLAUDE_LOG", log_path.to_string_lossy())
        .start()
        .await?;
    Ok((s, log_path))
}

/// A turn of `general` run to its end.
async fn finished(s: &Scenario, text: &str) -> Result<(String, Value), HarnessError> {
    let turn_id = s.gw.say_turn("general", text).await?;
    let turn =
        s.gw.wait_terminal("general", &turn_id, Duration::from_secs(30))
            .await?;
    Ok((turn_id, turn))
}

/// The text of the delivered reply of `turn_id`.
async fn reply(s: &Scenario, turn_id: &str) -> Result<String, HarnessError> {
    let messages = s.gw.messages("general").await?;
    let message = messages
        .iter()
        .find(|m| m["turn_id"] == turn_id && m["role"] == "assistant")
        .expect("assistant message");
    Ok(message["text"].as_str().unwrap_or_default().to_owned())
}

/// The values the fake logged as `<key>=<value>`, in order.
fn logged(log_path: &Path, key: &str) -> Result<Vec<String>, HarnessError> {
    Ok(std::fs::read_to_string(log_path)?
        .lines()
        .filter_map(|line| line.strip_prefix(key)?.strip_prefix('=').map(str::to_owned))
        .collect())
}

const BATCHING_HEADING: &str = "## Tool calls in one reply";

/// What claude's instruction file ends with.
const BATCHING: &str = "## Tool calls in one reply

Butler runs the tool calls of one reply one after another, in the order you write them, and every further reply makes the user wait. Save replies, never steps: the Work, its Plan and its settlement stay required wherever the instructions above ask for them. Put each call whose input you can already write into the same reply, also when it needs an earlier one to have run: start_work with the first look at the material; the Plan with the first changes and their check. Leave a call for the next reply when a result decides its input or whether to make it, or when it would be wrong unless every earlier call succeeded.
";

/// The tools agy is offered in the setup CLA-01 gives claude.
async fn offered_to_agy() -> Result<Vec<String>, HarnessError> {
    let setup = Setup::new("CLA-01-AGY")?
        .access(Access::FullAccess)
        .without_credential()
        .model(ModelChoice {
            model: "agy/gemini-4-neon".into(),
            effort: Some("high".into()),
        });
    let script_path = setup.sandbox.home.join("fake-agy-script.json");
    let log_path = setup.sandbox.home.join("fake-agy-log.jsonl");
    std::fs::write(
        &script_path,
        json!([[{ "list": true }, { "say": "listed" }]]).to_string(),
    )?;
    let s = setup
        .env(
            "BUTLER_AGY_BIN",
            fixture_binary("fake_agy")?.to_string_lossy(),
        )
        .env("FAKE_AGY_SCRIPT", script_path.to_string_lossy())
        .env("FAKE_AGY_LOG", log_path.to_string_lossy())
        .start()
        .await?;
    let (_, turn) = finished(&s, "List tools").await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}\n{}", s.agent.logs());
    let names = std::fs::read_to_string(&log_path)?
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|entry| entry["method"] == "tools")
        .and_then(|entry| serde_json::from_value(entry["names"].clone()).ok())
        .expect("tools entry in fake agy log");
    let definition = s
        .sandbox
        .data
        .join("external/agy/butler_app-general/.agents/agents/butler.md");
    let definition = std::fs::read_to_string(definition)?;
    assert!(!definition.contains(BATCHING_HEADING), "{definition}");
    s.finish().await?;
    Ok(names)
}

/// CLA-01: claude is offered Butler's tools as agy is, loaded up front, keeps
/// only ToolSearch of its own, and its hook lets exactly those through. It alone
/// is told to batch its calls.
#[tokio::test]
async fn cla_01_surface_launch_and_hook() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let hook = |name: &str| json!({ "hook": { "tool_name": name, "tool_input": {} } });
    let script = json!([[
        { "list": true },
        hook("Bash"),
        hook("TodoWrite"),
        hook("mcp__other__x"),
        hook("mcp__butler__not_offered"),
        hook("ToolSearch"),
        hook("mcp__butler__read_file"),
        { "say": "done" }
    ]]);
    let setup = Setup::new("CLA-01")?
        .access(Access::FullAccess)
        .without_credential()
        .model(claude_model());
    let (s, log_path) = start_claude(setup, script).await?;
    let (turn_id, turn) = finished(&s, "List tools").await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}\n{}", s.agent.logs());
    assert_eq!(reply(&s, &turn_id).await?, "done");
    let offered: Vec<String> = logged(&log_path, "tools")?[0]
        .split(',')
        .map(str::to_owned)
        .collect();
    assert_eq!(offered, offered_to_agy().await?);
    for name in [
        "read_file",
        "write_file",
        "edit_file",
        "run_command",
        "grep_files",
        "list_files",
        "web_read",
        "web_search",
    ] {
        assert!(offered.iter().any(|tool| tool == name), "{offered:?}");
    }
    assert!(
        !offered.iter().any(|tool| tool == "permission"),
        "{offered:?}"
    );
    assert_eq!(logged(&log_path, "result_sizes")?, ["51200"]);
    assert_eq!(logged(&log_path, "builtin_tools")?, ["[ToolSearch]"]);
    assert_eq!(logged(&log_path, "mcp_timeout")?, ["2147483647"]);
    assert_eq!(logged(&log_path, "always_load")?, ["true"]);
    let instructions = s
        .sandbox
        .data
        .join("external/claude/butler_app-general/instructions.md");
    let instructions = std::fs::read_to_string(instructions)?;
    assert!(instructions.ends_with(BATCHING), "{instructions}");
    assert_eq!(logged(&log_path, "permission_prompt_tool")?, ["false"]);
    assert_eq!(logged(&log_path, "file_mentions_disabled")?, ["1"]);
    // The version is judged where the turn runs: a version manager's shim
    // picks the CLI by folder.
    let chat_folder = canonicalize(s.sandbox.chat_folder("general")?)?;
    let probed = std::fs::read_to_string(log_path.with_extension("versions"))?;
    assert!(
        probed
            .lines()
            .any(|folder| canonicalize(folder).is_ok_and(|folder| folder == chat_folder)),
        "{probed}"
    );
    assert_eq!(
        logged(&log_path, "decision")?,
        [
            "deny Bash",
            "deny TodoWrite",
            "deny mcp__other__x",
            "deny mcp__butler__not_offered",
            "allow ToolSearch",
            "allow mcp__butler__read_file",
        ]
    );
    s.finish().await
}

/// CLA-10: a tool of the CLI's own that ran although Butler did not offer it
/// ends the turn as failed; a denied one, and ToolSearch, do not.
#[tokio::test]
async fn cla_10_builtin_that_ran_stops_the_turn() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let bash = |ignore_hook: bool| {
        json!({ "builtin": {
            "name": "Bash", "input": { "command": "true" }, "ignore_hook": ignore_hook
        } })
    };
    let script = json!([
        [
            bash(false),
            { "builtin": { "name": "ToolSearch", "input": { "query": "read" } } },
            { "say": "kept-running" }
        ],
        [bash(true), { "say": "should-not-deliver" }]
    ]);
    let setup = Setup::new("CLA-10")?
        .access(Access::FullAccess)
        .without_credential()
        .model(claude_model());
    let (s, _) = start_claude(setup, script).await?;
    let (turn_id, turn) = finished(&s, "Try a denied tool").await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}\n{}", s.agent.logs());
    assert_eq!(reply(&s, &turn_id).await?, "kept-running");
    let rows = tool_rows(&s.gw.messages("general").await?, &turn_id);
    assert!(rows.is_empty(), "{rows:?}");
    let (_, turn) = finished(&s, "Run a tool anyway").await?;
    assert_eq!(turn_state(&turn), "failed", "{turn}\n{}", s.agent.logs());
    assert_eq!(
        turn["safe_error_code"], "external_agent_foreign_tool",
        "{turn}"
    );
    let messages = s.gw.messages("general").await?;
    assert!(
        !json!(messages).to_string().contains("should-not-deliver"),
        "{messages:?}"
    );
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

/// CLA-14: an `@/path` in the message stays text, inside and outside the chat's folder.
#[tokio::test]
async fn cla_14_file_mentions_stay_text() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let marker = "mention-marker";
    let setup = Setup::new("CLA-14")?
        .without_credential()
        .model(claude_model());
    let chat_folder = setup.sandbox.chat_folder("general")?;
    let inside = chat_folder.join("inside.txt");
    let outside = setup.sandbox.home.join("outside.txt");
    std::fs::write(&inside, marker)?;
    std::fs::write(&outside, marker)?;
    let (s, log_path) = start_claude(setup, json!([[{ "say": "done" }]])).await?;
    let mentions = [
        format!("@{}", inside.display()),
        format!("@{}", outside.display()),
    ];
    let text = format!("Compare {} with {}", mentions[0], mentions[1]);
    let turn_id = s.gw.say_turn("general", &text).await?;
    let turn =
        s.gw.wait_terminal("general", &turn_id, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}\n{}", s.agent.logs());
    let log_text = std::fs::read_to_string(&log_path)?;
    let blocks: Vec<String> = serde_json::from_str(
        log_text
            .lines()
            .find_map(|line| line.strip_prefix("prompt_blocks="))
            .expect("prompt_blocks line in fake claude log"),
    )?;
    assert!(
        blocks
            .iter()
            .any(|block| mentions.iter().all(|mention| block.contains(mention))),
        "{blocks:?}"
    );
    assert!(
        log_text.lines().any(|line| line == "mentioned_files=[]"),
        "{log_text}"
    );
    assert!(!log_text.contains(marker), "{log_text}");
    let chat_folder = canonicalize(chat_folder)?;
    let probed = std::fs::read_to_string(log_path.with_extension("versions"))?;
    assert!(
        probed
            .lines()
            .any(|folder| canonicalize(folder).is_ok_and(|folder| folder == chat_folder)),
        "{probed}"
    );
    s.finish().await
}

/// CLA-05: the CLI gets no key or Butler setting from the agent, reads no
/// settings files, and its hook fails closed.
#[tokio::test]
async fn cla_05_isolated_environment_and_settings() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let keys = [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "ANTHROPIC_BASE_URL",
        "OPENAI_API_KEY",
        "BUTLER_TAVILY_API_KEY",
        "CLAUDE_CODE_USE_BEDROCK",
        "CLAUDE_CODE_SIMPLE",
        "CLAUDE_CODE_SAFE_MODE",
    ];
    let mut setup = Setup::new("CLA-05")?
        .without_credential()
        .model(claude_model());
    for key in keys {
        setup = setup.env(key, "dummy");
    }
    let (s, log_path) = start_claude(setup, json!([[{ "say": "done" }]])).await?;
    let turn_id = s.gw.say_turn("general", "Say done").await?;
    let turn =
        s.gw.wait_terminal("general", &turn_id, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}\n{}", s.agent.logs());
    let log_text = std::fs::read_to_string(&log_path)?;
    let names: Vec<&str> = log_text
        .lines()
        .find_map(|line| line.strip_prefix("env="))
        .expect("env line in fake claude log")
        .split(',')
        .collect();
    assert!(names.contains(&"BUTLER_TURN_TOKEN"), "{names:?}");
    assert!(keys.iter().all(|key| !names.contains(key)), "{names:?}");
    assert!(
        log_text.lines().any(|line| line == "setting_sources=[]"),
        "{log_text}"
    );
    assert!(
        log_text.lines().any(|line| line == "on_failure=block"),
        "{log_text}"
    );
    s.finish().await
}

/// CLA-06: a CLI too old to keep a turn inside Butler is never given one.
#[tokio::test]
async fn cla_06_old_cli_does_not_run() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = Setup::new("CLA-06")?
        .without_credential()
        .model(claude_model())
        .env("FAKE_CLAUDE_VERSION", "2.1.298");
    let script = json!([[{ "say": "should-not-deliver" }]]);
    let (s, log_path) = start_claude(setup, script).await?;
    let turn_id = s.gw.say_turn("general", "Say done").await?;
    let turn =
        s.gw.wait_terminal("general", &turn_id, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&turn), "failed", "{turn}\n{}", s.agent.logs());
    let messages = s.gw.messages("general").await?;
    assert!(
        !json!(messages).to_string().contains("should-not-deliver"),
        "{messages:?}"
    );
    // The fake logs from the moment it is launched for a turn.
    assert!(
        !log_path.exists(),
        "{}",
        std::fs::read_to_string(&log_path)?
    );
    s.finish().await
}
