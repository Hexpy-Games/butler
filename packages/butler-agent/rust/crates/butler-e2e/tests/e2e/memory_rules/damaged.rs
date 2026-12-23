//! A damaged intent leaves chats usable and recovery can finish the rule change.
use super::{forget, support};
use butler_e2e::e2e::{
    HarnessError,
    scenario::{Fixture, Setup},
};
use serde_json::json;
use std::fs;

const UPDATE: &str = "update_explicit_memory";
const SAVE: &str = "Remember this durable explicit rule: answer with metric units.";

#[tokio::test]
async fn rules_damaged_pending_change_keeps_chats_and_later_changes_working()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    tokio::try_join!(
        Box::pin(recover_case(forget::CORRECT, "archive")),
        Box::pin(recover_case(forget::CORRECT, "source")),
        Box::pin(recover_case(forget::CORRECT, "index")),
        Box::pin(recover_case(forget::FORGET, "archive")),
        Box::pin(recover_case(forget::FORGET, "graph")),
    )?;
    Ok(())
}

async fn recover_case(user: &str, stage: &str) -> Result<(), HarnessError> {
    let correction = user == forget::CORRECT;
    let change = if correction { "correct" } else { "forget" };
    let mut cassette = forget::stub()?;
    support::add_call(
        &mut cassette,
        SAVE,
        UPDATE,
        &json!({"kind":"instruction","text":"Answer with metric units.","source":SAVE}),
    );
    let setup = Setup::new(&format!("RULES-DAMAGED-{change}-{stage}"))?
        .fixture(Fixture::Empty)
        .stub_cassette(cassette)
        .env("BUTLER_E2E_RULE_CRASH_POINTS", "1");
    let mut s = forget::start(setup).await?;
    let data = s.sandbox.data.clone();
    let saved = support::tool(&s, "general", forget::GLOBAL, UPDATE).await?;
    assert_eq!(saved["ok"], true, "{saved}");
    support::committed(&data, &saved).await;
    let original = support::active_rules(&data).pop().unwrap();
    s.provider()?
        .add_placeholder("TARGET", original["handle"].as_str().unwrap());
    let state = data.join("state");
    fs::write(
        state.join("rule-crash-arm.json"),
        json!({"stage":stage}).to_string(),
    )?;
    let reply = s.provider()?.hold_after_tool(user);
    s.gw.say("general", user).await?;
    support::until(|| {
        support::read_json(&state.join("rule-crash-reached.json"))
            .is_some_and(|value| value["stage"] == stage)
    })
    .await;
    s.agent.kill9()?;
    reply.release();
    let memory = data.join("cognition/memory");
    let rules = memory.join("rules");
    let pending = rules.join("pending.json");
    let mut damaged = fs::read(&pending)?;
    damaged.truncate(damaged.len() / 2);
    fs::write(&pending, &damaged)?;
    let lease = support::hold_consolidation_lease(&data)?;
    s.restart().await?;
    let chat = support::new_chat(&s, "Chat during damaged rule recovery").await?;
    let section = support::active_section(&s, &chat, forget::ASK).await?;
    assert!(!section.contains("5400"), "{section}");
    assert_eq!(section.contains("6401"), correction, "{section}");
    assert_eq!(fs::read(&pending)?, damaged);
    drop(lease);
    support::until(|| {
        !pending.exists()
            && fs::read_dir(rules.join("captures")).is_ok_and(|mut rows| rows.next().is_none())
    })
    .await;
    let copies = fs::read_dir(rules.join("damaged"))?.collect::<Result<Vec<_>, _>>()?;
    assert_eq!(copies.len(), 1);
    assert_eq!(fs::read(copies[0].path())?, damaged);
    let log = fs::read_to_string(s.sandbox.logs.join("agent-2.log"))?;
    assert!(log.contains(copies[0].file_name().to_str().unwrap()));
    let record = original["record_id"].as_str().unwrap();
    assert_recovered_rule(&data, record, correction)?;
    let chat = support::new_chat(&s, "Save after damaged rule recovery").await?;
    let saved = support::tool(&s, &chat, SAVE, UPDATE).await?;
    assert_eq!(saved["ok"], true, "{saved}");
    support::committed(&data, &saved).await;
    for row in support::active_rules(&data) {
        support::until(|| support::projected(&data, &row)).await;
    }
    let sync = memory.join("queue/sync.jsonl");
    support::until(|| {
        fs::read_to_string(&sync).is_ok_and(|text| text.lines().all(|line| line.trim().is_empty()))
    })
    .await;
    s.finish().await?;
    Ok(())
}

fn assert_recovered_rule(
    data: &std::path::Path,
    record: &str,
    correction: bool,
) -> Result<(), HarnessError> {
    let rules = data.join("cognition/memory/rules");
    let binding = support::read_json(&rules.join(format!("{record}.source.json"))).unwrap();
    assert_eq!(binding["operations"].as_array().unwrap().len(), 2);
    let archives =
        fs::read_dir(rules.join("archive").join(record))?.collect::<Result<Vec<_>, _>>()?;
    assert_eq!(archives.len(), 1);
    assert_eq!(
        support::read_json(&archives[0].path()).unwrap()["text"],
        "The user's bike lock code is 5400."
    );
    let active = support::active_rules(data);
    assert_eq!(active.len(), usize::from(correction));
    if let Some(row) = active.first() {
        let record = row["record_id"].as_str().unwrap();
        assert_eq!(
            fs::read_to_string(rules.join(format!("{record}.md")))?,
            "The user's bike lock code is 6401."
        );
    }
    Ok(())
}
