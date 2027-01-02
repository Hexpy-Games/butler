use butler_e2e::e2e::{
    HarnessError,
    cassette::{Cassette, Chunk, ResponseRecord},
    chatgpt_wire::functions,
    scenario::{Scenario, Setup},
    security::AdminClient,
};
use butler_platform::sqlite::Connection;
use reqwest::Method;
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

pub(super) const FIRST_AT: &str = "2026-10-05T07:10:00.000Z";
pub(super) const LAST_AT: &str = "2026-10-05T07:11:00.000Z";
const SOURCE: &str = "claude-code";

pub(super) fn setup(name: &str) -> Result<Setup, HarnessError> {
    let mut cassette = Cassette::load("TOOL-01")?;
    cassette.exchanges.clear();
    let setup = Setup::new(name)?
        .stub_cassette(cassette)
        .clock_after_daily_jobs("2026-10-05T07:30:00.000Z")?;
    crate::memory_fixture::initialize_empty(&setup.sandbox.data)?;
    Ok(setup)
}

pub(super) async fn value(
    s: &Scenario,
    suffix: &str,
    body: Option<Value>,
) -> Result<Value, HarnessError> {
    let admin = AdminClient::new(s.gw.clone(), s.agent.launch.admin_credential().unwrap());
    let reply = admin
        .send(
            if body.is_some() {
                Method::POST
            } else {
                Method::GET
            },
            &format!("/security/agent-import/sessions{suffix}"),
            body,
            &[],
        )
        .await?;
    assert_eq!(reply.status, 200, "{suffix}: {}", reply.text);
    Ok(reply.data().clone())
}

pub(super) async fn start(s: &Scenario, ids: &[String]) -> Result<String, HarnessError> {
    let started = value(s, "/start", Some(json!({"source":SOURCE,"ids":ids}))).await?;
    Ok(started["run_id"].as_str().unwrap().to_owned())
}

pub(super) async fn undo(s: &Scenario, run: &str) -> Result<(), HarnessError> {
    value(s, "/undo", Some(json!({"run_id":run}))).await?;
    Ok(())
}

pub(super) async fn wait_run(
    s: &Scenario,
    mut ready: impl FnMut(&Value) -> Result<bool, HarnessError>,
) -> Result<Value, HarnessError> {
    let mut last = Value::Null;
    tokio::time::timeout(Duration::from_secs(120), async {
        loop {
            last = value(s, "/run?source=claude-code", None).await?;
            if ready(&last)? {
                return Ok(last.clone());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("import did not reach the requested state: {last}"))
}

pub(super) fn in_progress(run: &Value) -> bool {
    run["state"] == "importing"
        && run["done"]
            .as_u64()
            .is_some_and(|done| done >= 1 && done < run["total"].as_u64().unwrap())
}

pub(super) async fn finished(s: &Scenario, run: &str) -> Result<Value, HarnessError> {
    let answer = wait_run(s, |row| Ok(row["state"] == "idle" && row["run_id"] == run)).await?;
    Ok(answer["result"].clone())
}

pub(super) fn app(s: &Scenario) -> Result<Connection, HarnessError> {
    Ok(butler_platform::sqlite::open(
        s.sandbox.data.join("app-server/butler-client.sqlite"),
    )?)
}

pub(super) fn conversation(s: &Scenario) -> Result<Connection, HarnessError> {
    Ok(butler_platform::sqlite::open(
        s.sandbox.data.join("runtime/conversation-store.sqlite"),
    )?)
}

pub(super) fn chat_id(s: &Scenario, source: &str) -> Result<String, HarnessError> {
    Ok(app(s)?.query_row(
        "SELECT chat_id FROM app_agent_session_imports WHERE source_session_id=?1 AND state='ready'",
        [source],
        |row| row.get(0),
    )?)
}

pub(super) async fn view(
    s: &Scenario,
    chat: &str,
) -> Result<butler_e2e::e2e::gateway::Reply, HarnessError> {
    s.gw.get(&format!("/session-view?session_id={chat}")).await
}

pub(super) fn row(
    kind: &str,
    id: &str,
    parent: Option<&str>,
    at: &str,
    content: impl Into<Value>,
) -> Value {
    json!({"type":kind,"uuid":id,"parentUuid":parent,"timestamp":at,
        "message":{"role":kind,"content":content.into()}})
}

pub(super) fn source_file(
    home: &Path,
    folder: &str,
    id: &str,
    rows: impl IntoIterator<Item = Value>,
) -> Result<PathBuf, HarnessError> {
    let directory = home.join(".claude/projects").join(folder);
    fs::create_dir_all(&directory)?;
    let path = directory.join(format!("{id}.jsonl"));
    let mut out = BufWriter::new(fs::File::create(&path)?);
    for row in rows {
        serde_json::to_writer(&mut out, &row)?;
        writeln!(out)?;
    }
    out.flush()?;
    Ok(path)
}

pub(super) fn modified(path: &Path, age_days: u64) -> Result<(), HarnessError> {
    fs::File::options().write(true).open(path)?.set_times(
        fs::FileTimes::new()
            .set_modified(SystemTime::now() - Duration::from_secs(age_days * 86_400)),
    )?;
    Ok(())
}

/// A turn occupies its own import batch. File ages fix the order on every filesystem.
pub(super) fn conversations(
    home: &Path,
    folder: &str,
    sizes: &[usize],
) -> Result<Vec<String>, HarnessError> {
    let workspace = home.join(folder);
    fs::create_dir_all(&workspace)?;
    let text = "Marigold notes. ".repeat(3_200);
    let mut ids = Vec::new();
    for (index, &turns) in sizes.iter().enumerate() {
        let id = format!("{folder}-{index}");
        let rows = (0..turns).flat_map(|turn| {
            let user_id = format!("user-{turn}");
            let answer_id = format!("assistant-{turn}");
            let previous = (turn > 0).then(|| format!("assistant-{}", turn - 1));
            let content = if turns == 1 {
                format!("Marigold {id}")
            } else {
                text.clone()
            };
            let mut user = row(
                "user",
                &user_id,
                previous.as_deref(),
                FIRST_AT,
                json!(content),
            );
            if turn == 0 {
                user["cwd"] = json!(workspace);
            }
            [
                user,
                row(
                    "assistant",
                    &answer_id,
                    Some(&user_id),
                    LAST_AT,
                    json!("Saffron reply."),
                ),
            ]
        });
        let path = source_file(home, folder, &id, rows)?;
        modified(&path, index as u64)?;
        ids.push(id);
    }
    Ok(ids)
}

/// Wait for a partially written chat in both stores while the run has more work.
pub(super) async fn pending(
    s: &Scenario,
    run: &str,
    min_turns: i64,
) -> Result<(String, String), HarnessError> {
    let app = app(s)?;
    let conversation = conversation(s)?;
    let mut pending = None;
    wait_run(s, |status| {
        if status["run_id"] != run || !in_progress(status) {
            return Ok(false);
        }
        let row: Option<(String, String)> = app
            .query_row(
                "SELECT c.id,c.conversation_session_id FROM chats c
             JOIN app_agent_session_imports i ON i.chat_id=c.id
             WHERE i.run_id=?1 AND i.state='pending' AND i.turns>=?2",
                rusqlite::params![run, min_turns],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((_, session)) = &row {
            let stored: bool = conversation.query_row(
                "SELECT EXISTS(SELECT 1 FROM conversation_messages WHERE session_id=?1)",
                [session],
                |row| row.get(0),
            )?;
            if stored {
                pending = row;
            }
        }
        Ok(pending.is_some())
    })
    .await?;
    Ok(pending.unwrap())
}

pub(super) fn assert_unstored(s: &Scenario, excluded: &[&str]) -> Result<(), HarnessError> {
    for db in [
        "app-server/butler-client.sqlite",
        "runtime/conversation-store.sqlite",
    ] {
        for tail in ["", "-wal"] {
            let path = s.sandbox.data.join(format!("{db}{tail}"));
            let bytes = match std::fs::read(path) {
                Ok(bytes) => bytes,
                Err(err) if tail == "-wal" && err.kind() == std::io::ErrorKind::NotFound => {
                    continue;
                }
                Err(err) => return Err(err.into()),
            };
            for marker in excluded {
                assert!(
                    !bytes
                        .windows(marker.len())
                        .any(|window| window == marker.as_bytes()),
                    "{marker} stored in {db}{tail}"
                );
            }
        }
    }
    Ok(())
}

/// Script the model's read of an imported chat, including tool discovery if needed.
pub(super) fn read_import(body: &Value, id: &str) -> Option<ResponseRecord> {
    use crate::access_tiers::stub;
    let input = body["input"].as_array().unwrap();
    let tool = "read_conversation_session";
    let native = format!("native:{tool}");
    let args =
        json!({"conversation_session_id":id,"scope":"all_user_sessions","include_internal":true});
    let call = if input
        .iter()
        .any(|item| item["call_id"] == "read-import" && item["type"] == "function_call_output")
    {
        None
    } else if functions(body).any(|function| function["name"] == tool) {
        Some(stub::call("read-import", tool, &args))
    } else if input
        .iter()
        .any(|item| item["call_id"] == "describe-import" && item["type"] == "function_call_output")
    {
        Some(stub::call(
            "read-import",
            "tool_call",
            &json!({"id":native,"arguments":args}),
        ))
    } else {
        Some(stub::call(
            "describe-import",
            "tool_describe",
            &json!({"ids":[native]}),
        ))
    };
    call.map(|call| ResponseRecord {
        status: 200,
        headers: vec![],
        chunks: vec![Chunk {
            delay_ms: 0,
            text: crate::token_cache_support::wire(&call),
        }],
    })
}
