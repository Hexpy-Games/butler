use crate::{memory_fixture, memory_hot_cache::until, memory_reset_support};
use butler_e2e::e2e::fake_servers::{ChatBehavior, FakeServer};
use butler_e2e::e2e::scenario::{Fixture, Setup};
use butler_e2e::e2e::{HarnessError, fixtures};
use serde_json::Value;

#[tokio::test]
async fn mem_standing_cuts_reply_that_stays_over_cap() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let now = "2026-10-02T04:01:00.000Z";
    let answer = (0..100)
        .map(|line| format!("- line {line:02}: some fixed filler text"))
        .collect::<Vec<_>>()
        .join("\n");
    let server = FakeServer::local_models(ChatBehavior {
        answer: answer.clone(),
        chunk_delay: std::time::Duration::ZERO,
        ..ChatBehavior::default()
    })
    .await?;
    let setup = Setup::new("MEM-STANDING-CAP")?
        .fixture(Fixture::Empty)
        .env("BUTLER_E2E_APP_NOW", now)
        .env(
            "BUTLER_E2E_EMBED_MANIFEST",
            format!("{}/unavailable", server.base_url),
        );
    fixtures::onboarding_complete(&setup.sandbox.data)?;
    fixtures::scheduler_ran_today(&setup.sandbox.data, now)?;
    let mut s = setup.start().await?;
    let data = &s.sandbox.data;
    let memory = data.join("cognition/memory");
    let descriptor = memory.join("active-generation.json");
    until(|| descriptor.exists()).await;
    let active: Value = serde_json::from_slice(&std::fs::read(descriptor)?)?;
    let hot = memory
        .join("generations")
        .join(active["generation_id"].as_str().unwrap())
        .join("hot");
    memory_reset_support::local_model(&s, &server.base_url).await?;
    s.agent.terminate().await?;
    std::fs::create_dir_all(&hot)?;
    let sheet = hot.join("standing.md");
    std::fs::write(
        &sheet,
        "<!-- butler-standing {\"v\":3,\"through_at\":\"9999-12-31T00:00:00Z\",\"through_id\":\"~\",\"sources\":0,\"model\":\"old\",\"updated_at\":\"2026-10-01T00:00:00Z\"} -->\n- Old sheet line.",
    )?;
    memory_fixture::arm_consolidation(data, "2026-10-02T03:59:00.000Z")?;
    s.gw = s.agent.start_again().await?;
    let marker = data.join("state/scheduler/consolidation-cycle.json");
    until(|| {
        std::fs::read(&marker)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .is_some_and(|state| state["lastRunDate"] == now[..10])
    })
    .await;
    let standing: Vec<Value> = std::fs::read_dir(data.join("cognition/consolidation/logs"))?
        .map(|entry| std::fs::read_to_string(entry.unwrap().path()).unwrap())
        .flat_map(|text| {
            text.lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect::<Vec<Value>>()
        })
        .filter(|event| event["phase"] == "standing_facts")
        .collect();
    assert_eq!(standing.len(), 1, "{standing:?}");
    assert_eq!(standing[0]["metrics"]["calls"], 4, "{standing:?}");
    let content = std::fs::read_to_string(sheet)?;
    let (_, text) = content.split_once('\n').unwrap();
    assert!(!text.is_empty() && text.len() <= 3_000);
    assert!(
        answer
            .strip_prefix(text)
            .is_some_and(|rest| rest.starts_with('\n'))
    );
    s.finish().await
}
