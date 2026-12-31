//! A scenario answered by the fake claude or the fake agy, and what both wrote.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use butler_e2e::e2e::{
    HarnessError,
    binary::{crate_root, fixture_binary},
    config::ModelChoice,
    scenario::{Access, Scenario, Setup},
};
use butler_platform::command_sandbox;
use serde_json::{Value, json};

/// What Butler's check starts its request with.
pub(super) const CHECK: &str = "Butler checked this answer before delivering it; this is Butler's check, not a message from the user.";

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Cli {
    Claude,
    Agy,
}

pub(crate) struct External {
    pub s: Scenario,
    cli: Cli,
    log: PathBuf,
}

pub(crate) fn setup(cli: Cli, name: &str, access: Access) -> Result<Setup, HarnessError> {
    let (model, suffix) = match cli {
        Cli::Claude => ("claude-subscription/sonnet", "CLAUDE"),
        Cli::Agy => ("agy/gemini-4-neon", "AGY"),
    };
    Ok(Setup::new(&format!("{name}-{suffix}"))?
        .access(access)
        .without_credential()
        .model(ModelChoice {
            model: model.into(),
            effort: Some("medium".into()),
        }))
}

/// Starts `setup` with the fake program serving one `script` entry per prompt.
pub(crate) async fn start(cli: Cli, setup: Setup, script: Value) -> Result<External, HarnessError> {
    let (bin, name) = match cli {
        Cli::Claude => ("fake_claude", "CLAUDE"),
        Cli::Agy => ("fake_agy", "AGY"),
    };
    let script_path = setup.sandbox.home.join("fake-script.json");
    let log = setup.sandbox.home.join("fake.log");
    std::fs::write(&script_path, script.to_string())?;
    let s = setup
        .env(
            &format!("BUTLER_{name}_BIN"),
            fixture_binary(bin)?.to_string_lossy(),
        )
        .env(
            &format!("FAKE_{name}_SCRIPT"),
            script_path.to_string_lossy(),
        )
        .env(&format!("FAKE_{name}_LOG"), log.to_string_lossy())
        .start()
        .await?;
    Ok(External { s, cli, log })
}

impl External {
    pub(crate) fn lines(&self) -> Vec<String> {
        let text = std::fs::read_to_string(&self.log).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }

    fn entries(&self) -> Vec<Value> {
        let lines = self.lines();
        lines
            .iter()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    /// The text blocks of every prompt, in the order they were sent.
    pub(crate) fn prompts(&self) -> Vec<String> {
        match self.cli {
            Cli::Claude => self
                .lines()
                .iter()
                .filter_map(|line| {
                    line.strip_prefix("prompt_blocks=")
                        .or_else(|| line.strip_prefix("followup="))
                })
                .map(|blocks| {
                    let blocks: Vec<String> = serde_json::from_str(blocks).unwrap();
                    blocks.join("\n")
                })
                .collect(),
            Cli::Agy => self
                .entries()
                .iter()
                .filter(|entry| entry["method"] == "prompt_blocks")
                .map(|entry| {
                    let texts: Vec<String> =
                        serde_json::from_value(entry["texts"].clone()).unwrap();
                    texts.join("\n")
                })
                .collect(),
        }
    }

    /// The program processes started so far.
    pub(super) fn processes(&self) -> usize {
        match self.cli {
            Cli::Claude => self.lines().iter().filter(|line| *line == "launch").count(),
            Cli::Agy => self
                .entries()
                .iter()
                .filter(|entry| entry["method"] == "initialize")
                .count(),
        }
    }

    /// Waits for `count` Claude first prompts or Agy process starts.
    pub(super) async fn started(&self, count: usize) {
        let started = || match self.cli {
            Cli::Claude => self
                .lines()
                .iter()
                .filter(|line| line.starts_with("prompt_blocks="))
                .count(),
            Cli::Agy => self.processes(),
        };
        let deadline = Instant::now() + Duration::from_secs(30);
        while started() < count {
            assert!(Instant::now() < deadline, "{:#?}", self.lines());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Whether the last process took up the session the first one opened.
    pub(super) fn resumed_first_session(&self) -> bool {
        match self.cli {
            Cli::Claude => self
                .lines()
                .iter()
                .rfind(|line| line.starts_with("argv_resume="))
                .is_some_and(|line| line == "argv_resume=fake-session-1"),
            Cli::Agy => {
                let entries = self.entries();
                let first = entries.iter().find(|e| e["method"] == "session/new");
                let last = entries
                    .iter()
                    .rfind(|e| e["method"] == "session/new" || e["method"] == "session/load");
                first.zip(last).is_some_and(|(first, last)| {
                    last["method"] == "session/load" && last["sessionId"] == first["sessionId"]
                })
            }
        }
    }

    /// What the program was given back for its calls.
    pub(super) fn tool_results(&self) -> Vec<String> {
        match self.cli {
            Cli::Claude => self
                .lines()
                .iter()
                .filter_map(|line| line.strip_prefix("tool_result=").map(str::to_owned))
                .collect(),
            Cli::Agy => self
                .entries()
                .iter()
                .filter(|entry| entry["method"] == "tool_result")
                .filter_map(|entry| entry["text"].as_str().map(str::to_owned))
                .collect(),
        }
    }

    /// Waits until `sql`, a query for one boolean over the turn database, holds.
    pub(crate) async fn until(&self, sql: &str) -> Result<(), HarnessError> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if self.holds(sql)? {
                return Ok(());
            }
            assert!(
                Instant::now() < deadline,
                "never held: {sql}\n{:#?}\n{:#?}\n{}",
                self.dump(),
                self.lines(),
                self.s.agent.logs()
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    pub(super) fn holds(&self, sql: &str) -> Result<bool, HarnessError> {
        let db = self.db()?;
        // As a scalar subquery, a query that finds no row is simply not true.
        let sql = format!("SELECT ({sql})");
        Ok(db.query_row(&sql, [], |row| row.get::<_, Option<bool>>(0))? == Some(true))
    }

    fn db(&self) -> Result<rusqlite::Connection, HarnessError> {
        let path = self.s.sandbox.data.join("agent-runtime/btcc.sqlite");
        Ok(rusqlite::Connection::open(path)?)
    }

    /// Every turn and child result, for a failure message.
    fn dump(&self) -> Vec<String> {
        let sql = "SELECT concat_ws(' | ',session_id,semantic_state,suspension_reason,\
             json_extract(final_payload_json,'$.content')) FROM btcc_turns \
             UNION ALL SELECT concat_ws(' | ','result',child_session_id,status,summary) \
             FROM btcc_steward_results";
        let Ok(db) = self.db() else { return Vec::new() };
        let Ok(mut query) = db.prepare(sql) else {
            return Vec::new();
        };
        query
            .query_map([], |row| row.get(0))
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// The assistant texts of the chat that are not empty.
    pub(super) async fn answers(&self) -> Result<Vec<String>, HarnessError> {
        let messages = self.s.gw.messages("general").await?;
        Ok(messages
            .iter()
            .filter(|m| m["role"] == "assistant")
            .filter_map(|m| m["text"].as_str())
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
            .collect())
    }

    /// Waits for `text` to be one of the chat's delivered answers.
    pub(super) async fn answered(&self, text: &str) -> Result<(), HarnessError> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let messages = self.s.gw.messages("general").await?;
            if messages.iter().any(|m| {
                m["role"] == "assistant" && m["status"] == "delivered" && m["text"] == text
            }) {
                return Ok(());
            }
            assert!(
                Instant::now() < deadline,
                "no answer {text}: {messages:#?}\n{:#?}\n{}",
                self.dump(),
                self.s.agent.logs()
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// The chat's turn is parked on its child, with nothing to show for itself.
    pub(super) async fn chat_waits(&self) -> Result<(), HarnessError> {
        self.until(
            "SELECT suspension_reason='waiting_for_worker' FROM btcc_turns \
             WHERE session_id='butler/app-general' ORDER BY rowid DESC LIMIT 1",
        )
        .await
    }
}

/// A hook that runs one of the hook suite's scripts.
pub(super) fn script_hook(setup: &Setup, name: &str, env: &Value) -> Result<Value, HarnessError> {
    let extension = if command_sandbox::POSIX_SHELL {
        "sh"
    } else {
        "cmd"
    };
    let file = format!("{name}.{extension}");
    let to = setup.sandbox.home.join(&file);
    std::fs::copy(crate_root().join("tests/e2e/hooks").join(&file), &to)?;
    let shell: &[&str] = if command_sandbox::POSIX_SHELL {
        &["sh"]
    } else {
        &["cmd.exe", "/d", "/s", "/c"]
    };
    let mut args: Vec<String> = shell.iter().map(|part| (*part).to_owned()).collect();
    args.push(to.to_string_lossy().into_owned());
    Ok(json!({"id":name,"event":"Stop","type":"command","args":args,"env":env,"timeout_ms":60000}))
}

pub(super) fn configure(setup: &Setup, hook: &Value) -> Result<(), HarnessError> {
    let config = json!({"version":1,"hooks":[hook]});
    std::fs::write(setup.sandbox.data.join("hooks.json"), config.to_string())?;
    Ok(())
}

/// What the observing hook was handed, one payload per line.
pub(super) fn payloads(path: &Path) -> Result<Vec<Value>, HarnessError> {
    Ok(std::fs::read_to_string(path)?
        .trim_start_matches('\u{feff}')
        .lines()
        .filter(|line| !line.is_empty())
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?)
}
