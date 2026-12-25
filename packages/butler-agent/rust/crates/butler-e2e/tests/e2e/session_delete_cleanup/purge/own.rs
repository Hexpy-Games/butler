//! A chat that deletes itself is purged once its reply is delivered.
use super::script::{remembering, say};
use super::support::*;
use super::{chat, purged};
use crate::memory_stubs::text_complete;
use crate::rule_support as rules;
use butler_e2e::e2e::{
    HarnessError,
    events::{LiveEvents, event_turn_id},
    scenario::Scenario,
};
use serde_json::{Value, json};
use std::{path::PathBuf, time::Duration};

const MANAGE: &str = "native:manage_conversation_sessions";

/// The first row of the management call, once the model has been told it.
fn managed(s: &Scenario) -> Option<Value> {
    s.provider().ok()?.requests().iter().find_map(|request| {
        request["input"].as_array()?.iter().find_map(|item| {
            let output: Value = serde_json::from_str(item["output"].as_str()?).ok()?;
            let row = &output["output"]["results"][0];
            row.is_object().then(|| row.clone())
        })
    })
}

#[tokio::test]
async fn a_chat_that_deletes_itself_is_purged_after_its_reply() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = remembering("PURGE-OWN").await?;
    let (a, b) = (chat(&s, "A").await?, chat(&s, "B").await?);
    let (first, last, queued, other) = (needle(), needle(), needle(), needle());
    say(&s, &b, &format!("The lamp serial is {other}.")).await?;
    say(&s, &a, &format!("The kettle serial is {first}.")).await?;
    text_complete(&s.sandbox.data, 2).await?;
    // The script is read from the normalised request, which hides raw ids.
    s.provider()?.add_placeholder("SELF", a.clone());
    let steps = json!([
        ["tool_describe", {"ids":[MANAGE]}],
        ["tool_call", {"id":MANAGE,"arguments":{"action":"delete","session_ids":["{{SELF}}"]}}],
    ]);
    let script = json!({"about":"own","steps":steps,"say":format!("Deleting {last}")});
    // The first round after a tool is the tool's description; let it pass.
    s.provider()?.hold_after_tool(&last).release();
    let gate = s.provider()?.hold_after_tool(&last);
    let turn = s.gw.say_turn(&a, &format!("Run {script}")).await?;
    rules::until(|| managed(&s).is_some()).await;
    let row = managed(&s).unwrap_or_default();
    assert_eq!(
        (&row["ok"], &row["deferred"]),
        (&json!(true), &json!(true)),
        "{row}"
    );
    let chats = "SELECT count(*) FROM chats WHERE id=?1";
    assert_eq!(scalar(&*open(&s, APP)?, chats, &a)?, 1);
    let message = json!({"chat_id":a,"text":format!("Then note {queued}."),
        "client_message_id":uuid::Uuid::new_v4().to_string()});
    let reply = s.gw.post("/session-queue", message).await?;
    assert_eq!(reply.status, 202, "{}", reply.text);
    // The turn leaves with its chat, so its delivery is read from the events.
    let live = LiveEvents::subscribe(&s.gw, 0).await?;
    gate.release();
    live.wait_for(Duration::from_secs(30), |event| {
        event["type"] == "turn.state_changed"
            && event_turn_id(event) == Some(turn.as_str())
            && (event["payload"]["state"] == "delivered"
                || event["payload"]["turn"]["state"] == "delivered")
    })
    .await?;
    let app = open(&s, APP)?;
    rules::until(|| scalar(&app, chats, &a).is_ok_and(|count| count == 0)).await;
    purged(&s, &a).await?;
    let sent = s.provider()?.requests();
    assert!(
        !sent.iter().any(|r| r.to_string().contains(&queued)),
        "the queued message started"
    );
    s.agent.terminate().await?;
    let data = s.sandbox.data.clone();
    // A purge leaves the chat's own workspace folder and the files made in it.
    let workspace = PathBuf::from("chats").join(&a);
    for text in [&first, &last, &queued] {
        let mut left = holders(&data, text)?;
        left.retain(|path| !path.starts_with(&workspace));
        assert_eq!(left, [] as [PathBuf; 0]);
    }
    assert_ne!(holders(&data, &other)?, [] as [PathBuf; 0]);
    for (table, column) in [
        ("session_queued_messages", "chat_id"),
        ("session_queue_pauses", "chat_id"),
        ("app_session_deferred_actions", "chat_id"),
        ("turns", "chat_id"),
        ("messages", "chat_id"),
        ("app_session_delete_cleanups", "session_id"),
    ] {
        let sql = format!("SELECT count(*) FROM {table} WHERE {column}=?1");
        assert_eq!(scalar(&app, &sql, &a)?, 0, "{table}");
    }
    drop(app);
    s.gw = s.agent.start_again().await?;
    s.finish().await
}
