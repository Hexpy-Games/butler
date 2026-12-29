//! What still runs while a chat is deleted, and a deletion nobody waits for.
use super::script::{remembering, say};
use super::support::*;
use super::{chat, delete, left_for_later};
use crate::memory_stubs::text_complete;
use crate::purged::purged;
use crate::rule_support as rules;
use butler_e2e::e2e::{HarnessError, scenario::Scenario};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;

/// Chats whose stores are purged and whose receipt waits for the copies.
pub(super) fn purged_receipts(s: &Scenario) -> i64 {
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

/// Asks `chat` to run a command that needs an approval; returns its turn.
async fn ask(s: &Scenario, chat: &str, about: &str) -> Result<String, HarnessError> {
    let controls =
        s.gw.patch(
            &format!("/sessions/{chat}/controls"),
            json!({"access_mode":"ask_except_reads"}),
        )
        .await?;
    assert_eq!(controls.status, 200, "{}", controls.text);
    let script = json!({"about":about,"steps":[["run_command",
        {"command":"printf x >> approved.txt","state_effect":"mutation","summary":"Write a file"}]],"say":"Done."});
    let turn = s.gw.say_turn(chat, &format!("Run {script}")).await?;
    s.gw.wait_turn(chat, &turn, &["waiting_for_form"], Duration::from_secs(40))
        .await?;
    Ok(turn)
}

async fn allow(s: &Scenario, chat: &str, turn: &str) -> Result<(), HarnessError> {
    for card in s.gw.approval_requests(chat).await? {
        let request = card["request_ref"].as_str().unwrap_or_default();
        let reply =
            s.gw.post(
                &format!("/authority-requests/{request}/allow?session_id={chat}"),
                json!({"scope":"once"}),
            )
            .await?;
        assert!(reply.status < 300, "{}", reply.text);
    }
    s.gw.wait_turn(chat, turn, &["delivered"], Duration::from_secs(60))
        .await?;
    Ok(())
}

/// Replies that wait for a retry or an approval do not delay a purge, and
/// continue with what memory says after it.
#[tokio::test]
async fn parked_replies_neither_hold_a_purge_nor_lose_their_context() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = remembering("PURGE-PARKED").await?;
    let (gone, kept) = (needle(), needle());
    let (a, b) = (chat(&s, "A").await?, chat(&s, "B").await?);
    say(&s, &a, &format!("The kettle serial is {gone}.")).await?;
    say(&s, &b, &format!("The lamp serial is {kept}.")).await?;
    crate::memory_fixture::settle(&s.sandbox.data).await?;
    let (approved, parked, cut) = (
        chat(&s, "C").await?,
        chat(&s, "D").await?,
        chat(&s, "R").await?,
    );
    let turn = ask(&s, &approved, "answered-approval").await?;
    allow(&s, &approved, &turn).await?;
    let parked_turn = ask(&s, &parked, "parked-approval").await?;
    let _held = s.provider()?.hold_turn_reply("Wait here.");
    let cut_turn = s.gw.say_turn(&cut, "Wait here.").await?;
    // A title request quotes the message too, but not the deleted chat.
    rules::until(|| {
        s.provider().is_ok_and(|p| {
            p.requests().iter().any(|r| {
                let text = r.to_string();
                text.contains("Wait here.") && text.contains(&gone[8..])
            })
        })
    })
    .await;
    // Every prompt quotes the deleted chat before it goes.
    let quoting: Vec<String> = s
        .provider()?
        .requests()
        .iter()
        .map(Value::to_string)
        .collect();
    for marker in ["answered-approval", "parked-approval", "Wait here."] {
        assert!(
            quoting
                .iter()
                .any(|request| request.contains(marker) && request.contains(&gone[8..])),
            "{marker}: {quoting:#?}"
        );
    }
    s.agent.kill9()?;
    s.gw = s.agent.start_again().await?;
    s.gw.wait_turn(&cut, &cut_turn, &["failed"], Duration::from_secs(60))
        .await?;

    delete(&s, &a).await?;
    purged(&s, &a).await?;
    s.agent.terminate().await?;
    assert_eq!(holders(&s.sandbox.data, &gone)?, [] as [PathBuf; 0]);
    s.gw = s.agent.start_again().await?;

    let before = s.provider()?.request_count();
    let reply =
        s.gw.post(&format!("/turns/{cut_turn}/retry"), json!({}))
            .await?;
    assert!(reply.status < 300, "{}", reply.text);
    s.gw.wait_turn(&cut, &cut_turn, &["delivered"], Duration::from_secs(60))
        .await?;
    allow(&s, &parked, &parked_turn).await?;
    let sent: Vec<String> = s
        .provider()?
        .requests_since(before)
        .iter()
        .map(Value::to_string)
        .collect();
    assert!(
        !sent.iter().any(|request| request.contains(&gone[8..])),
        "{sent:#?}"
    );
    // The original request, today's memory and, after the approval, the result.
    for marks in [
        vec!["Wait here."],
        vec!["parked-approval", "function_call_output"],
    ] {
        assert!(
            sent.iter().any(|request| request.contains(&kept)
                && marks.iter().all(|mark| request.contains(mark))),
            "{marks:?}: {sent:#?}"
        );
    }
    let written = s
        .sandbox
        .data
        .join("chats")
        .join(&parked)
        .join("approved.txt");
    assert_eq!(std::fs::read_to_string(written)?, "x");
    assert_eq!(
        scalar(
            &*open(&s, BTCC)?,
            "SELECT count(*) FROM btcc_guided_tool_calls WHERE turn_id=?1 AND tool_name='run_command'",
            &parked_turn
        )?,
        1
    );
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
