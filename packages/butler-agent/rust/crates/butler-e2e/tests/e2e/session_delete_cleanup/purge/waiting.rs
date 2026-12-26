//! What still runs while a chat is deleted, and a deletion nobody waits for.
use super::script::{remembering, say};
use super::support::*;
use super::{chat, delete, left_for_later};
use crate::memory_stubs::text_complete;
use crate::purged::purged;
use crate::rule_support as rules;
use butler_e2e::e2e::{HarnessError, scenario::Scenario};
use std::path::PathBuf;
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

/// A turn cut by a crash stays live for a retry; the deletion ends it.
#[tokio::test]
async fn a_chat_with_a_turn_cut_by_a_crash_is_purged() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = remembering("PURGE-CRASHED").await?;
    let (gone, kept) = (needle(), needle());
    let (a, b) = (chat(&s, "A").await?, chat(&s, "B").await?);
    let _held = s.provider()?.hold_next_reply(&gone);
    let text = format!("The kettle serial is {gone}.");
    let turn = s.gw.say_turn(&a, &text).await?;
    rules::until(|| {
        s.provider()
            .is_ok_and(|p| p.requests().iter().any(|r| r.to_string().contains(&gone)))
    })
    .await;
    s.agent.kill9()?;
    s.gw = s.agent.start_again().await?;
    s.gw.wait_turn(&a, &turn, &["failed"], Duration::from_secs(60))
        .await?;
    delete(&s, &a).await?;
    purged(&s, &a).await?;
    // Memory work goes on: only B's turn is left to extract.
    say(&s, &b, &format!("The lamp serial is {kept}.")).await?;
    text_complete(&s.sandbox.data, 1).await?;
    s.agent.terminate().await?;
    let mut left = holders(&s.sandbox.data, &gone)?;
    left.retain(|path| !path.starts_with(PathBuf::from("chats").join(&a)));
    assert_eq!(left, [] as [PathBuf; 0]);
    s.gw = s.agent.start_again().await?;
    s.finish().await
}

/// The client is gone right after the commit; the purge must not need it.
#[tokio::test]
async fn a_deletion_completes_after_its_client_left() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = remembering("PURGE-ABANDONED").await?;
    let gone = needle();
    let a = chat(&s, "A").await?;
    say(&s, &a, &format!("The kettle serial is {gone}.")).await?;
    text_complete(&s.sandbox.data, 1).await?;
    s.agent.terminate().await?;
    let release = s.sandbox.data.join("delete-release");
    let env = &mut s.agent.launch;
    env.set_env("BUTLER_E2E_HOLD_POINT", "canon_session_delete");
    env.set_env("BUTLER_E2E_HOLD_RELEASE", release.to_string_lossy());
    s.gw = s.agent.start_again().await?;
    let (gw, path) = (s.gw.clone(), format!("/sessions/{a}?permanent=true"));
    let deleting = tokio::spawn(async move { gw.delete(&path).await });
    rules::until(|| release.with_extension("held").exists()).await;
    deleting.abort();
    let _ = deleting.await;
    // The server sees the closed connection before the hold ends.
    tokio::time::sleep(Duration::from_millis(500)).await;
    std::fs::write(&release, b"continue")?;
    purged(&s, &a).await?;
    s.finish().await
}
