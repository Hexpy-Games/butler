//! A turn that only repeats itself ends; one that keeps getting new results goes on.
use super::*;
use std::time::Instant;

/// Ends the wait early once the model was asked far more often than any limit allows.
async fn settled(
    s: &butler_e2e::e2e::scenario::Scenario,
    script: &stub::Script,
    id: &str,
) -> Result<serde_json::Value, HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let asked = script.requests.lock().unwrap().len();
        assert!(
            asked <= 60,
            "{:?}: the model was asked {asked} times without an end",
            script.mode
        );
        let turn = s.gw.turn("general", id).await?;
        if let Some(turn) = turn.filter(|t| ["delivered", "failed"].contains(&turn_state(t))) {
            return Ok(turn);
        }
        assert!(Instant::now() < deadline, "{}", s.agent.logs());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn a_turn_that_repeats_itself_ends_once() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    for (mode, asked, text) in [
        // Five recorded steps, five requests to go on, and the answer that ends the turn.
        (
            stub::Mode::Unfinished,
            5..=12,
            "The calculation is still pending.",
        ),
        (
            stub::Mode::RewordedRecords,
            5..=20,
            "The calculation is still pending.",
        ),
        (
            stub::Mode::LongUnfinished,
            5..=20,
            "The calculation is still pending.",
        ),
        (
            stub::Mode::SameResult,
            5..=20,
            "The calculation is still pending.",
        ),
        // An answer sent back before a newer one began must not come out.
        (stub::Mode::NewerAnswer, 5..=20, "Butler"),
        (stub::Mode::AlwaysEmpty, 1..=6, "Butler"),
    ] {
        let (s, script, server) = setup(mode, Access::FullAccess).await?;
        let id = s.gw.say_turn("general", stub::REQUEST).await?;
        settled(&s, &script, &id).await?;
        let count = script.requests.lock().unwrap().len();
        assert!(asked.contains(&count), "{mode:?}: asked {count} times");
        let messages = s.gw.messages("general").await?;
        // A partly written answer stays, marked incomplete, beside the one that ended the turn.
        let answers: Vec<_> = messages
            .iter()
            .filter(|m| m["role"] == "assistant" && m["incomplete"] != true)
            .collect();
        assert_eq!(answers.len(), 1, "{mode:?}: {answers:?}");
        let answer = answers[0]["text"].as_str().unwrap();
        if text == "Butler" {
            assert!(!answer.trim().is_empty(), "the user must see why it ended");
            let shown = serde_json::to_string(&messages)?;
            assert!(!shown.contains("out of date"), "{mode:?}: {shown}");
        } else {
            assert!(answer.contains(text), "{answer}");
        }
        s.finish().await?;
        server.abort();
    }
    Ok(())
}

#[tokio::test]
async fn new_results_between_requests_keep_a_long_turn_going() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    for mode in [stub::Mode::SlowProgress, stub::Mode::Polling] {
        let (s, script, server) = setup(mode, Access::FullAccess).await?;
        let id = s.gw.say_turn("general", stub::REQUEST).await?;
        let turn = settled(&s, &script, &id).await?;
        assert_eq!(turn_state(&turn), "delivered", "{turn}");
        assert_eq!(script.requests.lock().unwrap().len(), 23);
        let messages = s.gw.messages("general").await?;
        assert!(
            messages
                .iter()
                .any(|m| m["role"] == "assistant" && m["text"] == "The total is 42.")
        );
        s.finish().await?;
        server.abort();
    }
    Ok(())
}
