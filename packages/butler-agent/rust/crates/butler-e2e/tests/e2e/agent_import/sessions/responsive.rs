use super::fixture::*;
use butler_e2e::e2e::{HarnessError, provider::title_response, scenario::Scenario};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

#[tokio::test]
async fn chat_stays_responsive_during_import() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("SESSION-IMPORT-RESPONSIVE")?;
    let ids = conversations(&setup.sandbox.home, "basalt", &[512, 512, 512])?;
    let s = setup.start().await?;
    s.provider()?
        .set_chat_responder(|_| Some(title_response("Noted.")));
    let run = start(&s, &ids).await?;
    pending(&s, &run, 128).await?;
    let mut accepted = Vec::new();
    let mut largest = Duration::ZERO;
    send_batch(&s, "import", 7, &mut accepted, &mut largest).await?;

    let stop = value(&s, "/stop", Some(json!({})));
    let sending = send_batch(&s, "stop", 7, &mut accepted, &mut largest);
    tokio::try_join!(stop, sending)?;
    let stopped = finished(&s, &run).await?;
    assert_eq!(stopped["stopped"], true);
    assert_eq!(stopped["imported"], 1);

    undo(&s, &run).await?;
    wait_run(&s, |state| {
        Ok(state["state"] == "undoing" && state["run_id"] == run)
    })
    .await?;
    send_batch(&s, "undo", 6, &mut accepted, &mut largest).await?;
    let undone = finished(&s, &run).await?;
    assert_eq!(undone["removed"], 1);
    eprintln!(
        "SESSION-IMPORT-RESPONSIVE requests={} max_ms={:.3}",
        accepted.len(),
        largest.as_secs_f64() * 1_000.0
    );
    butler_e2e::assert_wall_clock_budget!(
        largest,
        Duration::from_secs(1),
        "slowest send during import"
    );

    for (_, reply) in &accepted {
        let turn = s.gw.accepted_turn(reply).await?;
        let finished =
            s.gw.wait_terminal("general", &turn, Duration::from_secs(30))
                .await?;
        assert_eq!(finished["state"], "delivered", "{finished}");
    }
    let messages = s.gw.messages("general").await?;
    let actual: Vec<_> = messages
        .iter()
        .filter(|m| m["role"] == "user")
        .map(|m| m["text"].as_str().unwrap())
        .collect();
    let expected: Vec<_> = accepted.iter().map(|(text, _)| text.as_str()).collect();
    assert_eq!(actual, expected);
    s.finish().await
}

async fn send_batch(
    s: &Scenario,
    phase: &str,
    count: usize,
    accepted: &mut Vec<(String, Value)>,
    largest: &mut Duration,
) -> Result<(), HarnessError> {
    for index in 0..count {
        let text = format!("Obsidian {phase} note {index}.");
        let body = json!({"chat_id":"general","text":text,"client_message_id":uuid::Uuid::new_v4().to_string()});
        let started = Instant::now();
        let reply = s.gw.post("/messages", body).await?;
        *largest = (*largest).max(started.elapsed());
        assert_eq!(reply.status, 202, "{phase}: {}", reply.text);
        accepted.push((text, reply.data().clone()));
    }
    Ok(())
}
