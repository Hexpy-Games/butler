//! Fake Claude CLI (`claude -p --input-format stream-json --output-format stream-json`) for E2E tests.
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test crate HTTP drivers"
)]

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use args::{CliArgs, parse_args};
use butler_e2e::e2e::fake_env::{
    last_relation_id, last_work_id, sensitive_env_names, wait_for_file, with_relation_id,
    with_work_id,
};
use env::{kept_names, turn_values};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[path = "fake_claude/args.rs"]
mod args;
#[path = "fake_claude/env.rs"]
mod env;
#[path = "fake_claude/steps.rs"]
mod steps;
use steps::{BuiltinStep, CallStep, HookStep, Step, message_id};

type FakeClaudeError = Box<dyn std::error::Error>;

struct FakeClaude {
    args: CliArgs,
    log_path: PathBuf,
    client: reqwest::Client,
    stdout: tokio::io::Stdout,
    linger_until: Option<PathBuf>,
    work_id: String,
    relation_id: String,
}

#[tokio::main]
async fn main() -> Result<(), FakeClaudeError> {
    let probe_args: Vec<_> = std::env::args().skip(1).collect();
    if probe_args == ["--version"] {
        log_version_folder()?;
        println!("{} (Claude Code)", version());
        return Ok(());
    }
    if probe_args == ["auth", "status", "--json"] {
        println!(r#"{{"loggedIn":true}}"#);
        return Ok(());
    }

    if probe_args
        .iter()
        .any(|arg| arg == "--no-session-persistence")
    {
        return one_shot(&probe_args);
    }

    let token = std::env::var("BUTLER_TURN_TOKEN").unwrap_or_default();
    let args = parse_args(&token)?;
    let script_path = PathBuf::from(std::env::var("FAKE_CLAUDE_SCRIPT")?);
    let log_path = PathBuf::from(std::env::var("FAKE_CLAUDE_LOG")?);
    let script: Vec<Vec<Step>> = serde_json::from_str(&std::fs::read_to_string(&script_path)?)?;
    let prompt_index = count_prompts(&log_path);
    let mut runner = FakeClaude {
        args,
        log_path,
        client: reqwest::Client::new(),
        stdout: tokio::io::stdout(),
        linger_until: None,
        work_id: String::new(),
        relation_id: String::new(),
    };
    runner.append_line("launch")?;
    let resumed = runner.args.resume.as_deref();
    let fresh = || {
        let earlier = std::fs::read_to_string(&runner.log_path).map_or(0, |log| {
            log.lines()
                .filter(|line| *line == "argv_resume=none")
                .count()
        });
        format!("fake-session-{}", earlier + 1)
    };
    let session_id = match resumed {
        Some(id) if runner.args.fork => format!("{id}-copy"),
        Some(id) => id.to_owned(),
        None => fresh(),
    };
    runner.append_line(&format!("argv_resume={}", resumed.unwrap_or("none")))?;
    runner.append_line(&format!("argv_fork={}", runner.args.fork))?;
    if let Some(id) = resumed
        && let Some(path) = std::env::var_os("FAKE_CLAUDE_GONE")
        && std::fs::read_to_string(path).is_ok_and(|gone| gone.lines().any(|line| line == id))
    {
        let id = uuid::Uuid::new_v4().to_string();
        runner.write_json(&json!({
            "type": "result", "subtype": "error_during_execution", "is_error": true, "session_id": id,
        })).await?;
        std::process::exit(1);
    }
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let first = lines.next_line().await?;
    runner.log_launch_surface(first.as_deref().unwrap_or_default())?;
    runner
        .write_json(&json!({
            "type": "system", "subtype": "init", "session_id": session_id,
            "claude_code_version": version()
        }))
        .await?;
    runner.note_ids(first.as_deref().unwrap_or_default());
    let mut index = prompt_index;
    loop {
        let (said, failed) = runner
            .run_steps(script.get(index).cloned().unwrap_or_default())
            .await?;
        let mut result =
            json!({"type":"result","subtype":"success","result":said,"session_id":session_id});
        if failed {
            result["is_error"] = json!(true);
        }
        runner.write_json(&result).await?;
        // Like the CLI, the process takes further prompts until stdin closes.
        let Some(line) = lines.next_line().await? else {
            break;
        };
        index = count_prompts(&runner.log_path);
        let message: Value = serde_json::from_str(&line)?;
        runner.append_line(&format!("followup={}", json!(texts_of(&message))))?;
        runner.note_ids(&line);
    }
    if let Some(release) = &runner.linger_until {
        wait_for_file(release).await;
        runner.append_line(&format!("exited={}", std::process::id()))?;
    }
    Ok(())
}

/// The version `--version` and `system/init` report.
fn version() -> String {
    std::env::var("FAKE_CLAUDE_VERSION").unwrap_or_else(|_| "2.1.299".into())
}

/// Records where `--version` ran, beside the turn log so that the log still
/// appears only once a turn is launched.
fn log_version_folder() -> Result<(), FakeClaudeError> {
    let Some(log_path) = std::env::var_os("FAKE_CLAUDE_LOG") else {
        return Ok(());
    };
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(PathBuf::from(log_path).with_extension("versions"))?;
    writeln!(file, "{}", std::env::current_dir()?.display())?;
    Ok(())
}

/// A one-shot question: logs the launch, then prints its scripted messages.
fn one_shot(args: &[String]) -> Result<(), FakeClaudeError> {
    let script_path = std::env::var("FAKE_CLAUDE_ONE_SHOT_SCRIPT")?;
    let log_path = std::env::var("FAKE_CLAUDE_ONE_SHOT_LOG")?;
    let script: Vec<Vec<Value>> = serde_json::from_str(&std::fs::read_to_string(script_path)?)?;
    let launch_index = std::fs::read_to_string(&log_path).map_or(0, |text| text.lines().count());
    let stdin = std::io::read_to_string(std::io::stdin())?;
    let cwd = std::env::current_dir()?;
    let record = json!({
        "pid": std::process::id(),
        "args": args,
        "stdin": stdin,
        "env": sensitive_env_names(),
        "cwd": cwd.to_string_lossy(),
        "cwd_entries": std::fs::read_dir(&cwd)?.count(),
    });
    let mut log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)?;
    log.write_all(format!("{record}\n").as_bytes())?;
    for message in script.get(launch_index).into_iter().flatten() {
        if message["hang"] == true {
            std::thread::sleep(Duration::from_secs(600));
        } else {
            println!("{message}");
        }
    }
    Ok(())
}

impl FakeClaude {
    /// Logs the isolation flags, environment names and first prompt's text blocks.
    fn log_launch_surface(&self, first_line: &str) -> Result<(), FakeClaudeError> {
        if let Some(sources) = &self.args.setting_sources {
            self.append_line(&format!("setting_sources=[{sources}]"))?;
        }
        if let Some(on_failure) = &self.args.on_failure {
            self.append_line(&format!("on_failure={on_failure}"))?;
        }
        let tools = self.args.tools.as_deref().unwrap_or("default");
        self.append_line(&format!("builtin_tools=[{tools}]"))?;
        let timeout = self.args.mcp_timeout.unwrap_or_default();
        self.append_line(&format!("mcp_timeout={timeout}"))?;
        self.append_line(&format!("always_load={}", self.args.always_load))?;
        let prompt_tool = self.args.permission_prompt_tool;
        self.append_line(&format!("permission_prompt_tool={prompt_tool}"))?;
        self.append_line(&format!("env={}", sensitive_env_names().join(",")))?;
        let mentions = std::env::var("CLAUDE_CODE_DISABLE_FILE_MENTIONS").unwrap_or_default();
        self.append_line(&format!("file_mentions_disabled={mentions}"))?;
        self.append_line(&format!("kept_env={}", kept_names().join(",")))?;
        self.append_line(&format!("turn_env={}", turn_values()))?;
        let settings_env = &self.args.settings_env;
        self.append_line(&format!("settings_env={settings_env}"))?;
        self.append_line(&format!("pid={}", std::process::id()))?;
        let message: Value = serde_json::from_str(first_line)?;
        let texts = texts_of(&message);
        self.append_line(&format!("prompt_blocks={}", json!(texts)))?;
        self.append_line(&format!(
            "mentioned_files={}",
            json!(mentioned_files(&texts))
        ))
    }

    /// `line` is a stdin message or a tool result.
    fn note_ids(&mut self, line: &str) {
        let text = serde_json::from_str::<Value>(line)
            .ok()
            .filter(|message| message["type"] == "user")
            .map_or_else(
                || line.to_owned(),
                |message| {
                    let text = texts_of(&message).join("\n");
                    if let Some(relation_id) = last_relation_id(&text) {
                        self.relation_id = relation_id;
                    }
                    text
                },
            );
        if let Some(work_id) = last_work_id(&text) {
            self.work_id = work_id;
        }
    }

    async fn run_steps(&mut self, steps: Vec<Step>) -> Result<(String, bool), FakeClaudeError> {
        let mut said = String::new();
        let mut last_result = String::new();
        for step in steps {
            match step {
                Step::Call { call } => {
                    last_result = self.call_butler(&message_id(), call).await?;
                }
                Step::Reply { reply } => {
                    let id = message_id();
                    for call in reply {
                        last_result = self.call_butler(&id, call).await?;
                    }
                }
                Step::Builtin { builtin } => self.run_builtin(builtin).await?,
                Step::Hook { hook } => {
                    let decision = self.call_hook(&hook).await?;
                    self.append_line(&format!("decision={decision} {}", hook.tool_name))?;
                }
                Step::List { list: true } => self.log_mcp_tools().await?,
                Step::List { list: false } => {}
                Step::Wait { wait_for } => wait_for_file(&wait_for).await,
                Step::Linger { linger_until } => self.linger_until = Some(linger_until),
                Step::Fail { fail } => return Ok((fail, true)),
                Step::Say { say } => {
                    let say = say.replace("$LAST_RESULT", &last_result);
                    said.push_str(&say);
                    let id = message_id();
                    let content = json!([{"type": "text", "text": say}]);
                    self.write_json(&json!({
                        "type": "assistant",
                        "message": {"id": id, "role": "assistant", "content": content}
                    }))
                    .await?;
                }
            }
        }
        Ok((said, false))
    }

    /// Calls a Butler tool as the CLI does: the model's `tool_use`, the hook,
    /// the MCP call, then the `tool_result`.
    async fn call_butler(
        &mut self,
        message: &str,
        call: CallStep,
    ) -> Result<String, FakeClaudeError> {
        let hook = HookStep {
            tool_name: format!("mcp__butler__{}", call.name),
            tool_input: with_relation_id(
                &with_work_id(&call.arguments, &self.work_id),
                &self.relation_id,
            ),
        };
        let id = self.write_tool_use(message, &hook).await?;
        let (text, is_error) = if self.call_hook(&hook).await? == "allow" {
            self.call_mcp_tool(&call.name, &hook.tool_input).await?
        } else {
            ("Denied by the hook.".to_owned(), true)
        };
        self.note_ids(&text);
        self.write_tool_result(&id, &text, is_error).await?;
        self.append_line(&format!("tool_result={}", text.replace('\n', " ")))?;
        Ok(text)
    }

    async fn run_builtin(&mut self, builtin: BuiltinStep) -> Result<(), FakeClaudeError> {
        let hook = HookStep {
            tool_name: builtin.name,
            tool_input: builtin.input,
        };
        let id = self.write_tool_use(&message_id(), &hook).await?;
        let allowed = builtin.ignore_hook || self.call_hook(&hook).await? == "allow";
        let text = if allowed {
            builtin.result
        } else {
            "Denied by the hook.".to_owned()
        };
        self.write_tool_result(&id, &text, !allowed).await
    }

    async fn write_tool_use(
        &mut self,
        message: &str,
        hook: &HookStep,
    ) -> Result<String, FakeClaudeError> {
        let id = format!("toolu_{}", uuid::Uuid::new_v4().simple());
        let block = json!({
            "type": "tool_use", "id": id, "name": hook.tool_name, "input": hook.tool_input
        });
        self.write_json(&json!({
            "type": "assistant",
            "message": {"id": message, "role": "assistant", "content": [block]}
        }))
        .await?;
        Ok(id)
    }

    async fn write_tool_result(
        &mut self,
        id: &str,
        text: &str,
        is_error: bool,
    ) -> Result<(), FakeClaudeError> {
        let block = json!({
            "type": "tool_result", "tool_use_id": id, "content": text, "is_error": is_error
        });
        self.write_json(&json!({
            "type": "user",
            "message": {"role": "user", "content": [block]}
        }))
        .await
    }

    async fn call_mcp_tool(
        &self,
        name: &str,
        arguments: &Value,
    ) -> Result<(String, bool), FakeClaudeError> {
        let params = json!({"name": name, "arguments": arguments});
        let parsed = self.mcp_request("tools/call", params).await?;
        let is_error = parsed.get("error").is_some()
            || parsed.pointer("/result/isError") == Some(&Value::Bool(true));
        let text = parsed
            .pointer("/result/content/0/text")
            .and_then(Value::as_str)
            .map_or_else(|| parsed.to_string(), str::to_owned);
        Ok((text, is_error))
    }

    async fn call_hook(&self, hook: &HookStep) -> Result<String, FakeClaudeError> {
        let url = self.args.hook_url.as_deref().ok_or("missing hook url")?;
        let auth = self.args.hook_auth.as_deref().unwrap_or_default();
        let body = json!({
            "hook_event_name": "PreToolUse",
            "tool_name": hook.tool_name,
            "tool_input": hook.tool_input
        });
        let response = self
            .client
            .post(url)
            .header("content-type", "application/json")
            .header("authorization", auth)
            .body(body.to_string())
            .send()
            .await?;
        let parsed: Value = response.json().await?;
        Ok(parsed
            .pointer("/hookSpecificOutput/permissionDecision")
            .and_then(Value::as_str)
            .unwrap_or("deny")
            .to_owned())
    }

    /// One MCP request on a freshly initialized connection.
    async fn mcp_request(&self, method: &str, params: Value) -> Result<Value, FakeClaudeError> {
        let url = self.args.mcp_url.as_deref().ok_or("missing mcp url")?;
        let auth = self.args.mcp_auth.as_deref().unwrap_or_default();
        let init = json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "fake-claude", "version": "1.0"}}
        });
        let _ = self.mcp_post(url, auth, &init).await?;
        let body = json!({"jsonrpc": "2.0", "id": 2, "method": method, "params": params});
        self.mcp_post(url, auth, &body).await
    }

    /// Logs the offered tool names and the result sizes they declare.
    async fn log_mcp_tools(&self) -> Result<(), FakeClaudeError> {
        let parsed = self.mcp_request("tools/list", json!({})).await?;
        let tools = parsed
            .pointer("/result/tools")
            .and_then(Value::as_array)
            .ok_or("no tool list")?;
        let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
        self.append_line(&format!("tools={}", names.join(",")))?;
        let mut sizes: Vec<String> = tools
            .iter()
            .map(|t| t["_meta"]["anthropic/maxResultSizeChars"].to_string())
            .collect();
        sizes.dedup();
        self.append_line(&format!("result_sizes={}", sizes.join(",")))
    }

    async fn mcp_post(
        &self,
        url: &str,
        auth: &str,
        body: &Value,
    ) -> Result<Value, FakeClaudeError> {
        let response = self
            .client
            .post(url)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("authorization", auth)
            .body(body.to_string())
            .send()
            .await?;
        let text = response.text().await?;
        Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    fn append_line(&self, line: &str) -> Result<(), FakeClaudeError> {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log_path)?;
        // One write, so that processes running side by side keep whole lines.
        file.write_all(format!("{line}\n").as_bytes())?;
        Ok(())
    }

    async fn write_json(&mut self, value: &Value) -> Result<(), FakeClaudeError> {
        let line = format!("{}\n", serde_json::to_string(value)?);
        self.stdout.write_all(line.as_bytes()).await?;
        self.stdout.flush().await?;
        Ok(())
    }
}

/// The files the real CLI would read by itself: every `@/path` of the prompt, unless it is told not to.
fn mentioned_files(texts: &[&str]) -> Vec<String> {
    if std::env::var("CLAUDE_CODE_DISABLE_FILE_MENTIONS").is_ok_and(|value| value == "1") {
        return Vec::new();
    }
    texts
        .iter()
        .flat_map(|text| text.split_whitespace())
        .filter_map(|word| word.strip_prefix('@'))
        .filter_map(|path| std::fs::read_to_string(path).ok())
        .collect()
}

/// The prompts the script has served, over every process so far.
fn count_prompts(log_path: &Path) -> usize {
    std::fs::read_to_string(log_path).map_or(0, |text| {
        text.lines()
            .filter(|line| line.starts_with("prompt_blocks=") || line.starts_with("followup="))
            .count()
    })
}

/// The text blocks of a stdin user message.
fn texts_of(message: &Value) -> Vec<&str> {
    let content = &message["message"]["content"];
    match content.as_str() {
        Some(text) => vec![text],
        None => content
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|block| block["text"].as_str())
            .collect(),
    }
}
