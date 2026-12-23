//! Concurrent foreground mutations and shutdown during real fragmented compaction.
use super::super::memory_response;
use super::{ASK, batch, memory_stubs};
use crate::{memory_fixture, memory_wiring_more::support};
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    fixtures,
    scenario::{Fixture, Scenario, Setup},
};
use serde_json::{Value, json};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use tokio::io::AsyncReadExt;

const OLD: &str = "Always end replies with good day.";
const LATEST: &str = "Always format dates as YYYY-MM-DD.";
const SAVE_OLD: &str = "Remember this instruction: always end replies with good day.";
const SAVE_NEW: &str = "Remember this instruction: always format dates as YYYY-MM-DD.";
const RECALL_LATEST: &str = "Recall my current bike lock code.";
const FORGET: &str = "Forget my saved bike lock instruction.";
const RECALL_AFTER_FORGET: &str = "Can you still recall my bike lock code?";
/// lance_maintenance::RETAINED_VERSIONS: versions a prune keeps.
const RETAINED_VERSIONS: u64 = 32;

#[tokio::test]
async fn revised_instruction_prunes_retired_vectors_without_consolidation()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    let revisions = [
        (
            "Remember my bike lock code is 5400.",
            "The user's bike lock code is 5400.",
            "always",
        ),
        (
            "Correct my saved bike lock code to 6401.",
            "The user's bike lock code is 6401.",
            "always",
        ),
        (
            "For the next 7 days my bike lock code is 7310.",
            "The user's bike lock code is 7310.",
            "7 days",
        ),
        (
            "Correct my saved bike lock code to 8642.",
            "The user's bike lock code is 8642.",
            "always",
        ),
    ];
    let s = revision_prune_setup(&revisions)?.start().await?;
    s.provider()?.set_memory_responder(support::meaning);
    s.select_model(&s.model).await?;
    s.patch_settings(json!({"access_mode":"full_access"}), "access mode")
        .await?;
    let data = &s.sandbox.data;
    for (index, (prompt, text, duration)) in revisions.into_iter().enumerate() {
        let saved = support::tool(&s, "general", prompt, "update_explicit_memory").await?;
        assert_eq!(saved["ok"], true, "{saved}");
        support::until(|| {
            support::active_rules(data).iter().any(|row| {
                let record = row["record_id"].as_str().unwrap();
                row["handle"] == saved["rule"]
                    && std::fs::read_to_string(
                        data.join(format!("cognition/memory/rules/{record}.md")),
                    )
                    .is_ok_and(|body| body == text)
            })
        })
        .await;
        if duration != "always" {
            memory_fixture::settle(data).await?;
            memory_stubs::vectors_complete(data, index as u64 + 2).await?;
            assert_eq!(
                inspect("inspect", data).await?["row_count"],
                current_vector_units(data)?,
                "a superseded instruction kept its vector rows"
            );
            continue;
        }
        let rule = support::active_rules(data).pop().unwrap();
        support::projection(data, &rule).await;
        if index == 0 {
            s.provider()?
                .add_placeholder("TARGET", saved["rule"].as_str().unwrap());
            batch::recall(&s, "general", ASK).await?;
        }
        memory_stubs::vectors_complete(data, index as u64 + 2).await?;
    }
    memory_fixture::wait_parked(&s).await;
    let current = current_vector_units(data)?;
    assert!(current > 0);
    assert_eq!(inspect("inspect", data).await?["row_count"], current);
    let recalled = batch::recall(&s, "general", RECALL_LATEST).await?;
    assert!(
        recalled["output"]["results"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| {
                row.to_string().contains("8642")
                    && row["channels"]
                        .as_array()
                        .is_some_and(|channels| channels.iter().any(|channel| channel == "vector"))
            }),
        "{recalled}"
    );
    forget_revised_instruction(&s, revisions.len() as u64 + 3).await?;
    s.finish().await
}

fn revision_prune_setup(revisions: &[(&str, &str, &str)]) -> Result<Setup, HarnessError> {
    let mut cassette = Cassette::load("MEM-01")?;
    for (index, (prompt, text, duration)) in revisions.iter().enumerate() {
        let mut args =
            json!({"kind":"instruction","text":text,"source":prompt,"duration":duration});
        if index > 0 {
            args["replaces"] = json!("{{TARGET}}");
        }
        support::add_call(&mut cassette, prompt, "update_explicit_memory", &args);
    }
    let recall = json!({"cue":"bike lock code","scope":"all_user_sessions","include_vector":true});
    for prompt in [ASK, RECALL_LATEST, RECALL_AFTER_FORGET] {
        support::add_call(&mut cassette, prompt, "recall_memory", &recall);
    }
    support::add_call(
        &mut cassette,
        FORGET,
        "forget_explicit_memory",
        &json!({"rule":"{{TARGET}}","source":FORGET}),
    );
    let model = cassette.meta.model.clone();
    let setup = Setup::new("MEM-REVISION-VECTOR-PRUNE")?
        .fixture(Fixture::Empty)
        .stub_cassette(cassette)
        .env("BUTLER_MEMORY_SYNC_TRACE", "1");
    let data = &setup.sandbox.data;
    fixtures::ready(data, &model, fixtures::FIXTURE_TIME)?;
    let path = data.join("butler.config.json");
    let mut config: Value = serde_json::from_slice(&std::fs::read(&path)?)?;
    config["cognition"] = json!({"consolidationCycle":{"enabled":false}});
    std::fs::write(path, serde_json::to_vec(&config)?)?;
    assert!(fixtures::embedding_assets(data)?);
    Ok(setup)
}

async fn forget_revised_instruction(s: &Scenario, turns: u64) -> Result<(), HarnessError> {
    let forgotten = support::tool(s, "general", FORGET, "forget_explicit_memory").await?;
    assert_eq!(forgotten["ok"], true, "{forgotten}");
    let data = &s.sandbox.data;
    memory_fixture::settle(data).await?;
    memory_stubs::vectors_complete(data, turns).await?;
    assert_eq!(
        inspect("inspect", data).await?["row_count"],
        current_vector_units(data)?
    );
    let recalled = batch::recall(s, "general", RECALL_AFTER_FORGET).await?;
    assert!(
        support::typed_evidence(&recalled["output"]["results"])
            .iter()
            .all(|row| !support::evidence_text(row).contains("8642")),
        "{recalled}"
    );
    Ok(())
}

fn current_vector_units(data: &Path) -> Result<u64, HarnessError> {
    let graph = butler_platform::sqlite::open_with_flags(
        memory_stubs::graph_path(data)?,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    Ok(graph.query_row(
        "SELECT COUNT(*) FROM memory_vector_units u JOIN memory_projection_jobs j USING(job_id)
         JOIN memory_chunks c ON c.memory_chunk_id=j.episode_id AND c.current_revision=j.revision
         WHERE c.status='active' AND u.state='complete'",
        [],
        |row| row.get(0),
    )?)
}

#[tokio::test]
async fn fragmented_compaction_releases_write_lease_and_cancels_on_shutdown()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (setup, remember, code) = setup()?;
    let release = setup.sandbox.root.join("compact-release");
    let mut s = setup.env("BUTLER_MEMORY_SYNC_TRACE", "1").start().await?;
    assert_eq!(s.turn("general", &remember).await?.1["state"], "delivered");
    memory_stubs::text_complete(&s.sandbox.data, 1).await?;
    let saved = instruction(&s, &format!("The user's bike lock code is {code}.")).await?;
    batch::recall(&s, "general", ASK).await?;
    memory_stubs::vectors_complete(&s.sandbox.data, 2).await?;
    assert_eq!(s.turn("general", SAVE_OLD).await?.1["state"], "delivered");
    memory_stubs::vectors_complete(&s.sandbox.data, 3).await?;
    let old = instruction(&s, OLD).await?;
    s.agent.terminate().await?;
    let seeded = inspect("fragment", &s.sandbox.data).await?;
    assert_eq!(seeded["full_fragment_ids"].as_array().unwrap().len(), 1);
    assert!(seeded["fragments"].as_u64().unwrap() > 32);
    s.agent
        .launch
        .set_env("BUTLER_E2E_HOLD_POINT", "memory_vector_compact");
    s.agent.launch.set_env(
        "BUTLER_E2E_HOLD_RELEASE",
        release.to_string_lossy().into_owned(),
    );
    s.gw = s.agent.start_again().await?;
    batch::recall(&s, "general", ASK).await?;
    wait_held(&release.with_extension("held")).await?;
    let before = inspect("inspect", &s.sandbox.data).await?;
    assert!(before["fragments"].as_u64().unwrap() > 32);
    // The hold is reached by Lance's remapper after writing replacement files.
    // Foreground owners must acquire the same consolidation lease meanwhile.
    let started = Instant::now();
    assert_eq!(s.turn("general", SAVE_NEW).await?.1["state"], "delivered");
    let latest = instruction(&s, LATEST).await?;
    let write_ms = started.elapsed().as_millis();
    let started = Instant::now();
    let forgotten = s.gw.send(reqwest::Method::DELETE, &format!("/memory/instructions/{}", old["handle"].as_str().unwrap()), Some(json!({"expected_revision":old["revision"], "project_id":null, "operation_id":uuid::Uuid::new_v4().to_string()}).to_string())).await?;
    assert_eq!(forgotten.status, 200, "{}", forgotten.text);
    let forget_ms = started.elapsed().as_millis();
    assert_instructions(&s, &saved, &latest).await?;
    assert!(!release.exists(), "compaction hold was released");
    assert!(!s.agent.current_logs().await?.contains("compact_ms="));
    let started = Instant::now();
    s.agent.terminate().await?;
    let shutdown = started.elapsed();
    butler_e2e::assert_wall_clock_budget!(
        shutdown,
        Duration::from_secs(8),
        "shutdown during compaction"
    );
    assert!(
        !release.exists(),
        "shutdown waited for the hold to be released"
    );
    let stopped = inspect("inspect", &s.sandbox.data).await?;
    assert_eq!(
        stopped, before,
        "cancelled maintenance changed committed rows"
    );
    s.agent.launch.unset_env("BUTLER_E2E_HOLD_POINT");
    s.agent.launch.unset_env("BUTLER_E2E_HOLD_RELEASE");
    s.gw = s.agent.start_again().await?;
    let loaded = batch::reply_after_load(&s, ASK)?;
    let (recalled, ()) = tokio::try_join!(batch::recall(&s, "general", ASK), loaded)?;
    // Forget fences the old instruction immediately; recall keeps its vector lane.
    assert!(
        recalled["output"]["results"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["channels"]
                .as_array()
                .unwrap()
                .iter()
                .any(|channel| channel == "vector")),
        "{recalled}"
    );
    memory_stubs::vectors_complete(&s.sandbox.data, 6).await?;
    wait_logged(&s, "compact_ms=").await?;
    let pruned = wait_logged(&s, "versions_pruned=").await?;
    let pruned_at: u64 = pruned
        .rsplit("version=")
        .next()
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    crate::memory_fixture::settle(&s.sandbox.data).await?;
    let after = inspect("inspect", &s.sandbox.data).await?;
    let written_since = after["version"].as_u64().unwrap() - pruned_at;
    assert!(
        after["versions"].as_u64().unwrap() <= RETAINED_VERSIONS + written_since,
        "compaction must prune the versions it superseded: {pruned}"
    );
    assert_eq!(
        after["full_fragment_ids"], seeded["full_fragment_ids"],
        "compaction rewrote a full fragment"
    );
    let retired = retired_keys(&s.sandbox.data)?;
    for (key, row) in before["rows"].as_object().unwrap() {
        match after["rows"].get(key) {
            Some(kept) => assert_eq!(kept, row, "compaction changed {key}"),
            None => assert!(
                retired.iter().any(|(k, _)| k == key),
                "compaction lost {key}"
            ),
        }
    }
    let episodes: Vec<_> = retired
        .iter()
        .filter(|(_, kind)| kind == "episode")
        .collect();
    assert!(
        !episodes.is_empty(),
        "the forgotten instruction had no vector row"
    );
    for (key, _) in episodes {
        assert!(
            after["rows"].get(key).is_none(),
            "forgotten vector row {key} was retained"
        );
    }
    assert_rows_and_latest(&s.sandbox.data, &after)?;
    assert_instructions(&s, &saved, &latest).await?;
    eprintln!(
        "COMPACTION fragments_before={} rows_before={} rows_after={} versions={} write_ms={write_ms} forget_ms={forget_ms} shutdown_ms={} held_until_shutdown=true latest_content=true",
        before["fragments"],
        before["row_count"],
        after["row_count"],
        after["versions"],
        shutdown.as_millis()
    );
    s.finish().await
}

fn setup() -> Result<(Setup, String, String), HarnessError> {
    let (setup, remember, code) = batch::setup("MEM-COMPACTION")?;
    let mut cassette = Cassette::load("MEM-01")?;
    for (prompt, name, arguments) in [
        (ASK, "recall_memory", json!({"cue":"bike lock code"})),
        (
            SAVE_OLD,
            "update_explicit_memory",
            json!({"kind":"instruction", "text":OLD, "source":SAVE_OLD}),
        ),
        (
            SAVE_NEW,
            "update_explicit_memory",
            json!({"kind":"instruction", "text":LATEST, "source":SAVE_NEW}),
        ),
    ] {
        let mut call = cassette.exchanges[0].clone();
        call.request.key.user_request = prompt.into();
        call.response = memory_response(
            &json!({"type":"function_call", "id":"fc_compaction", "call_id":"call_compaction", "name":name, "status":"completed", "arguments":arguments.to_string()}),
        );
        let mut answer = cassette.exchanges[1].clone();
        answer.request.key.user_request = prompt.into();
        cassette.exchanges.extend([call, answer]);
    }
    memory_stubs::extraction(&mut cassette, ASK)?;
    Ok((setup.stub_cassette(cassette), remember, code))
}

async fn instruction(s: &Scenario, text: &str) -> Result<Value, HarnessError> {
    let list = s.gw.get("/memory/instructions").await?;
    assert_eq!(list.status, 200, "{}", list.text);
    Ok(list.data()["instructions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["text"] == text)
        .unwrap_or_else(|| panic!("missing {text}: {}", list.text))
        .clone())
}

async fn assert_instructions(
    s: &Scenario,
    saved: &Value,
    latest: &Value,
) -> Result<(), HarnessError> {
    let list = s.gw.get("/memory/instructions").await?;
    assert_eq!(list.status, 200, "{}", list.text);
    let mut actual = list.data()["instructions"].as_array().unwrap().clone();
    let mut expected = vec![saved.clone(), latest.clone()];
    actual.sort_by_key(|row| row["handle"].as_str().unwrap().to_owned());
    expected.sort_by_key(|row| row["handle"].as_str().unwrap().to_owned());
    assert_eq!(actual, expected);
    Ok(())
}

async fn inspect(command: &str, data: &Path) -> Result<Value, HarnessError> {
    let output =
        tokio::process::Command::new(butler_e2e::e2e::binary::fixture_binary("e2e-companion")?)
            .arg("e2e-memory-vectors")
            .arg(command)
            .arg(data)
            .output()
            .await?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(serde_json::from_slice(&output.stdout)?)
}

async fn wait_held(path: &Path) -> Result<(), HarnessError> {
    tokio::time::timeout(Duration::from_secs(90), async {
        while !path.exists() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("fragmented compaction did not reach its commit boundary");
    Ok(())
}

async fn wait_logged(s: &Scenario, marker: &str) -> Result<String, HarnessError> {
    let mut log = tokio::fs::File::open(s.sandbox.logs.join("agent-3.log")).await?;
    tokio::time::timeout(Duration::from_secs(90), async {
        let mut appended = String::new();
        loop {
            log.read_to_string(&mut appended).await?;
            if let Some(line) = appended
                .split_inclusive('\n')
                .filter_map(|line| line.strip_suffix('\n'))
                .find(|line| line.contains(marker))
            {
                break Ok(line.to_owned());
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("restart must log {marker}"))
}

fn retired_keys(data: &Path) -> Result<Vec<(String, String)>, HarnessError> {
    let graph = rusqlite::Connection::open_with_flags(
        memory_stubs::graph_path(data)?,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    let mut query = graph.prepare(
        "SELECT k.value, u.record_kind FROM memory_vector_units u
         JOIN memory_projection_jobs j USING(job_id)
         JOIN memory_chunks c ON c.memory_chunk_id=j.episode_id,
         json_each(u.receipt_json,'$.vector_keys') k
         WHERE u.state='complete' AND c.status='forgotten'",
    )?;
    Ok(query
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<Vec<_>, _>>()?)
}

fn assert_rows_and_latest(data: &Path, after: &Value) -> Result<(), HarnessError> {
    let graph = rusqlite::Connection::open_with_flags(
        memory_stubs::graph_path(data)?,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    let mut query = graph.prepare("SELECT json_extract(receipt_json,'$.vector_keys[0]'), owner_id, owner_revision, j.revision, projection_text FROM memory_vector_units u JOIN memory_projection_jobs j USING(job_id) JOIN memory_chunks c ON c.memory_chunk_id=j.episode_id AND c.current_revision=j.revision WHERE u.state='complete' ORDER BY unit_id")?;
    let rows = query
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(
        after["row_count"],
        rows.len() + 33 + 8192,
        "missing or extra committed vector rows"
    );
    let mut latest = false;
    for (key, owner, revision, source, text) in rows {
        let row = &after["rows"][key];
        assert_eq!(row["owner_id"], owner);
        assert_eq!(row["owner_revision"], revision);
        assert_eq!(row["source_revision"], source);
        latest |= text.contains(SAVE_NEW);
    }
    assert!(
        latest,
        "the write made during compaction was not indexed after restart"
    );
    Ok(())
}
