//! ONE-01 to ONE-05: chat titles asked of the external Claude CLI one-shot.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "E2E assertions")]

use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use butler_e2e::e2e::{
    HarnessError,
    config::ModelChoice,
    gateway::turn_state,
    scenario::{Scenario, Setup},
};
use butler_platform::process_control::{Liveness, liveness};
use serde_json::{Value, json};

struct OneShot {
    s: Scenario,
    script: PathBuf,
    log: PathBuf,
}

impl OneShot {
    async fn start(name: &str, turns: Value, launches: Value) -> Result<Self, HarnessError> {
        Self::start_version(name, "2.1.299", turns, launches).await
    }

    async fn start_version(
        name: &str,
        version: &str,
        turns: Value,
        launches: Value,
    ) -> Result<Self, HarnessError> {
        let setup = Setup::new(name)?.without_credential().model(ModelChoice {
            model: "claude-subscription/sonnet".into(),
            effort: Some("medium".into()),
        });
        let home = setup.sandbox.home.clone();
        let turn_script = home.join("fake-claude-script.json");
        std::fs::write(&turn_script, turns.to_string())?;
        let script = home.join("fake-claude-one-shot-script.json");
        let log = home.join("fake-claude-one-shot-log.jsonl");
        let fake = butler_e2e::e2e::binary::fixture_binary("fake_claude")?;
        let s = setup
            .env("BUTLER_CLAUDE_BIN", fake.to_string_lossy())
            .env("FAKE_CLAUDE_VERSION", version)
            .env("FAKE_CLAUDE_SCRIPT", turn_script.to_string_lossy())
            .env(
                "FAKE_CLAUDE_LOG",
                home.join("fake-claude-log.txt").to_string_lossy(),
            )
            .env("FAKE_CLAUDE_ONE_SHOT_SCRIPT", script.to_string_lossy())
            .env("FAKE_CLAUDE_ONE_SHOT_LOG", log.to_string_lossy())
            // What a user's shell may carry: two switches and a sign-in.
            .env("CLAUDE_CODE_PLUGIN_DIRS", "personal")
            .env("CLAUDE_CODE_INVENTED_SWITCH", "personal")
            .env("CLAUDE_CODE_OAUTH_TOKEN", "dummy")
            .start()
            .await?;
        std::fs::write(&script, launches.to_string())?;
        Ok(Self { s, script, log })
    }

    async fn first_message(&self, text: &str, state: &str) -> Result<String, HarnessError> {
        let reply = self
            .s
            .gw
            .post(
                "/sessions",
                json!({"kind":"chat","title":text,"initial_message":text}),
            )
            .await?;
        assert_eq!(reply.status, 201, "{}", reply.text);
        let chat = reply.data()["session"]["id"].as_str().unwrap().to_owned();
        self.say(&chat, text, state).await?;
        Ok(chat)
    }

    /// Sends `text` to `chat` and waits for the turn to end in `state`.
    async fn say(&self, chat: &str, text: &str, state: &str) -> Result<(), HarnessError> {
        let turn_id = self.s.gw.say_turn(chat, text).await?;
        let turn = self
            .s
            .gw
            .wait_terminal(chat, &turn_id, Duration::from_secs(30))
            .await?;
        assert_eq!(turn_state(&turn), state, "{turn}\n{}", self.s.agent.logs());
        Ok(())
    }

    fn launches(&self) -> Vec<Value> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    async fn title(&self, chat: &str) -> String {
        let reply = self.s.gw.get("/sessions").await.unwrap();
        reply.data()["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|session| session["id"] == chat)
            .unwrap()["title"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn skipped(&self) -> usize {
        self.s
            .agent
            .logs()
            .lines()
            .filter(|line| line.contains("[session-title]") && line.contains("reason=provider"))
            .count()
    }
}

fn init(tools: &Value) -> Value {
    json!({"type":"system","subtype":"init","claude_code_version":"2.1.299","tools":tools})
}

fn answer(text: &str) -> Value {
    json!({"type":"result","subtype":"success","result":text})
}

fn failure() -> Value {
    json!({"type":"result","subtype":"success","is_error":true,"result":"Refused"})
}

fn done_turns() -> Value {
    json!(vec![[json!({"say":"done"})]; 8])
}

async fn wait(what: &str, mut done: impl AsyncFnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !done().await {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect(what);
}

fn pid(launch: &Value) -> u32 {
    u32::try_from(launch["pid"].as_u64().unwrap()).unwrap()
}

fn cwd(launch: &Value) -> &Path {
    Path::new(launch["cwd"].as_str().unwrap())
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// ONE-01: the title is asked of an isolated program without tools, twice when
/// the first reply is no title, and never taken from a run that reports tools.
#[tokio::test]
async fn one_01_title_comes_from_the_program_without_tools() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut titled = answer("Login error fix");
    titled["usage"] = json!({"input_tokens":10,"cache_creation_input_tokens":20,
        "cache_read_input_tokens":30,"output_tokens":5});
    let one = OneShot::start(
        "ONE-01",
        done_turns(),
        json!([
            [init(&json!([])), answer("")],
            [init(&json!([])), titled],
            [init(&json!(["Bash"])), answer("Unsafe title")],
        ]),
    )
    .await?;
    let text = "Login fails after update";
    let chat = one.first_message(text, "delivered").await?;
    wait("the title", async || {
        one.title(&chat).await == "Login error fix"
    })
    .await;
    let launches = one.launches();
    assert_eq!(launches.len(), 2, "{launches:?}");
    let launch = &launches[1];
    let args: Vec<&str> = launch["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|arg| arg.as_str().unwrap())
        .collect();
    for expected in [["--tools", ""], ["--disallowedTools", "mcp__*"]] {
        assert!(args.windows(2).any(|pair| pair == expected), "{args:?}");
    }
    for flag in [
        "--strict-mcp-config",
        "--safe-mode",
        "--no-session-persistence",
        "--disable-slash-commands",
    ] {
        assert!(args.contains(&flag), "{args:?}");
    }
    for flag in ["--mcp-config", "--resume"] {
        assert!(!args.contains(&flag), "{args:?}");
    }
    // The `env` of the user's own settings loses to these.
    let settings = args
        .iter()
        .position(|arg| *arg == "--settings")
        .expect("--settings");
    assert_eq!(
        serde_json::from_str::<Value>(args[settings + 1])?,
        json!({"env": {
            "CLAUDE_CODE_DISABLE_ATTACHMENTS": "1",
            "CLAUDE_CODE_DISABLE_FILE_MENTIONS": "1",
            "CLAUDE_CODE_DISABLE_AUTO_MEMORY": "1",
        }})
    );
    assert!(args.iter().all(|arg| !arg.contains(text)), "{args:?}");
    assert!(launch["stdin"].as_str().unwrap().contains(text), "{launch}");
    let env = launch["env"].as_array().unwrap();
    assert!(!env.contains(&json!("BUTLER_TURN_TOKEN")), "{env:?}");
    for name in [
        "CLAUDE_CODE_DISABLE_ATTACHMENTS",
        "CLAUDE_CODE_DISABLE_FILE_MENTIONS",
    ] {
        assert!(env.contains(&json!(name)), "{env:?}");
    }
    assert!(env.contains(&json!("CLAUDE_CODE_OAUTH_TOKEN")), "{env:?}");
    for name in ["CLAUDE_CODE_PLUGIN_DIRS", "CLAUDE_CODE_INVENTED_SWITCH"] {
        assert!(!env.contains(&json!(name)), "{env:?}");
    }
    assert_eq!(launch["cwd_entries"], 0, "{launch}");
    wait("the program and its folder to go", async || {
        !cwd(launch).exists() && liveness(pid(launch)) == Liveness::Gone
    })
    .await;
    let metrics =
        std::fs::read_to_string(one.s.sandbox.data.join("metrics/prompt-cache-usage.jsonl"))?;
    let row = metrics
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|row| row["phase"] == "title" && row["promptTokens"].as_f64() == Some(60.0))
        .expect("title usage row");
    assert_eq!(row["model"], "claude-subscription/sonnet", "{row}");
    assert_eq!(row["authMode"], "subscription", "{row}");

    let second = one
        .first_message("Rename the export button", "delivered")
        .await?;
    wait("the skipped title", async || one.skipped() == 1).await;
    assert_ne!(one.title(&second).await, "Unsafe title");
    assert_eq!(one.launches().len(), 3);
    one.s.finish().await
}

/// ONE-02: after a rejected usage limit the program is not started until the
/// limit resets.
#[tokio::test]
async fn one_02_a_usage_limit_rests_until_its_reset() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let limited = json!([{"fail":"Usage limit reached"}]);
    let turns = json!([limited, limited, [{"say":"done"}]]);
    let one = OneShot::start("ONE-02", turns, json!([])).await?;
    let reset = now() + 20;
    std::fs::write(
        &one.script,
        json!([
            [
                init(&json!([])),
                {"type":"rate_limit_event","rate_limit_info":{"status":"rejected","resetsAt":reset}},
                failure(),
            ],
            [init(&json!([])), answer("After reset")],
        ])
        .to_string(),
    )?;
    one.first_message("Plan the garden beds", "failed").await?;
    wait("the limited title", async || one.skipped() == 1).await;
    one.first_message("Sort the tax papers", "failed").await?;
    wait("the resting title", async || one.skipped() == 2).await;
    assert_eq!(one.launches().len(), 1);
    assert!(now() < reset, "the rest was not observed before its reset");
    tokio::time::sleep(Duration::from_secs(reset + 1 - now())).await;
    let chat = one
        .first_message("Book the train tickets", "delivered")
        .await?;
    wait("the title", async || {
        one.title(&chat).await == "After reset"
    })
    .await;
    assert_eq!(one.launches().len(), 2);
    one.s.finish().await
}

/// ONE-03: a signed-out program is not started again until it answers a turn.
#[tokio::test]
async fn one_03_a_signed_out_program_rests_until_a_turn_succeeds() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let signed_out = json!([{"fail":"Not logged in"}]);
    let done = json!([{"say":"done"}]);
    let one = OneShot::start(
        "ONE-03",
        json!([signed_out, signed_out, done, done]),
        json!([
            [
                init(&json!([])),
                {"type":"assistant","error":"authentication_failed"},
                failure(),
            ],
            [init(&json!([])), answer("Signed in again")],
        ]),
    )
    .await?;
    let first = one.first_message("Draft the invitation", "failed").await?;
    wait("the signed-out title", async || one.skipped() == 1).await;
    one.first_message("Compare the two quotes", "failed")
        .await?;
    wait("the resting title", async || one.skipped() == 2).await;
    assert_eq!(one.launches().len(), 1);
    one.say(&first, "Try the invitation again", "delivered")
        .await?;
    let chat = one
        .first_message("List the guests to call", "delivered")
        .await?;
    wait("the title", async || {
        one.title(&chat).await == "Signed in again"
    })
    .await;
    assert_eq!(one.launches().len(), 2);
    one.s.finish().await
}

/// ONE-04: two programs run at once, and a stopped agent leaves none behind.
#[tokio::test]
async fn one_04_two_at_once_and_none_after_exit() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let hang = json!([init(&json!([])), {"hang":true}]);
    let mut one = OneShot::start("ONE-04", done_turns(), json!([hang, hang, hang])).await?;
    one.first_message("Water the office plants", "delivered")
        .await?;
    one.first_message("Summarize the meeting", "delivered")
        .await?;
    one.first_message("Find the missing receipt", "delivered")
        .await?;
    wait("two launches", async || one.launches().len() >= 2).await;
    let launches = one.launches();
    assert_eq!(launches.len(), 2, "{launches:?}");
    one.s.agent.terminate().await?;
    for launch in &launches {
        assert_eq!(liveness(pid(launch)), Liveness::Gone, "{launch}");
        assert!(!cwd(launch).exists(), "{launch}");
    }
    assert_eq!(one.launches().len(), 2);
    one.s.finish().await
}

/// ONE-05: a program too old to leave an `@/path` alone gets neither the message nor the title question,
/// and the model catalog says which version it needs.
#[tokio::test]
async fn one_05_an_old_program_is_not_asked() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let one = OneShot::start_version(
        "ONE-05",
        "2.1.298",
        done_turns(),
        json!([[init(&json!([])), answer("Should not be asked")]]),
    )
    .await?;
    one.first_message("Sum up @/etc/hosts", "failed").await?;
    wait("the skipped title", async || one.skipped() == 1).await;
    let launches = one.launches();
    assert!(launches.is_empty(), "{launches:?}");
    let db = butler_platform::sqlite::open(one.s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let raw: String = db.query_row(
        "SELECT final_payload_json FROM btcc_turns WHERE final_payload_json LIKE '%runtimeFailure%'",
        [],
        |row| row.get(0),
    )?;
    let payload: Value = serde_json::from_str(&raw)?;
    assert_eq!(
        payload["runtimeFailure"]["cause"], "Claude CLI must be 2.1.299 or newer.",
        "{payload}"
    );
    let catalog = one.s.gw.get("/model-catalog").await?;
    let model = catalog.data()["models"]
        .as_array()
        .and_then(|models| {
            models
                .iter()
                .find(|model| model["model_ref"] == "claude-subscription/sonnet")
        })
        .expect("the Claude model");
    assert_eq!(model["availability"], "update_required", "{model}");
    assert_eq!(model["min_version"], "2.1.299", "{model}");
    one.s.finish().await
}
