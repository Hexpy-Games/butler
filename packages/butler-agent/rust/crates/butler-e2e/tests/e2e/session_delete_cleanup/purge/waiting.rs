//! A live turn that still uses an older prompt copy holds back only the copies.
use super::script::{remembering, say};
use super::support::*;
use super::{chat, delete, left_for_later};
use crate::memory_stubs::text_complete;
use crate::purged::purged;
use crate::rule_support as rules;
use butler_e2e::e2e::{HarnessError, scenario::Scenario};
use std::time::Duration;

/// Chats whose stores are purged and whose receipt waits for the copies.
fn purged_receipts(s: &Scenario) -> i64 {
    open(s, APP)
        .and_then(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM app_session_delete_cleanups WHERE purged_at IS NOT NULL",
                [],
                |row| row.get(0),
            )?)
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn a_waiting_turn_holds_back_only_the_prompt_copies() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = remembering("PURGE-WAITING").await?;
    let (a, b) = (chat(&s, "A").await?, chat(&s, "B").await?);
    let waiting = chat(&s, "W").await?;
    let (first, second) = (needle(), needle());
    say(&s, &a, &format!("The kettle serial is {first}.")).await?;
    say(&s, &b, &format!("The lamp serial is {second}.")).await?;
    text_complete(&s.sandbox.data, 2).await?;
    let gate = s.provider()?.hold_turn_reply("Wait here.");
    let turn = s.gw.say_turn(&waiting, "Wait here.").await?;
    rules::until(|| {
        s.provider().is_ok_and(|p| {
            p.requests()
                .iter()
                .any(|r| r.to_string().contains("Wait here."))
        })
    })
    .await;
    delete(&s, &a).await?;
    delete(&s, &b).await?;
    // The copies pass gives up on the live turn and both receipts stay.
    rules::until(|| purged_receipts(&s) == 2).await;
    left_for_later(&s, 0).await?;
    assert_eq!(purged_receipts(&s), 2);
    for text in [&first, &second] {
        let left = holders(&s.sandbox.data, text)?;
        assert!(
            !left
                .iter()
                .any(|path| path.starts_with("app-server")
                    || path.starts_with("runtime/conversation")),
            "{left:#?}"
        );
    }
    let turn_row = s.gw.turn(&waiting, &turn).await?;
    assert!(turn_row.is_some_and(|row| row["state"] != "delivered"));
    gate.release();
    s.gw.wait_terminal(&waiting, &turn, Duration::from_secs(60))
        .await?;
    s.agent.terminate().await?;
    s.gw = s.agent.start_again().await?;
    purged(&s, &a).await?;
    purged(&s, &b).await?;
    s.agent.terminate().await?;
    for text in [&first, &second] {
        assert_eq!(
            holders(&s.sandbox.data, text)?,
            [] as [std::path::PathBuf; 0]
        );
    }
    s.gw = s.agent.start_again().await?;
    s.finish().await
}
