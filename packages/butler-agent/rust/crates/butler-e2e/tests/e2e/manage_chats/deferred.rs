//! Actions on the replying conversation run after its reply.
use super::*;
use crate::access_tiers::authority::{approve, delivered};
use butler_e2e::e2e::{
    events::{LiveEvents, event_turn_id},
    gateway::{TERMINAL, turn_id_of},
    provider::ReplyGate,
};

struct Held {
    s: Scenario,
    chat: String,
    turn: String,
    gate: ReplyGate,
}

/// A chat acting on itself, with the reply after the tool result held.
async fn held(name: &str, action: &str) -> Result<Held, HarnessError> {
    let s = setup(name, Access::FullAccess).await?;
    let chat = chat(&s, "Errand").await?;
    let call = format!("self-{action}");
    let mut arguments = json!({"action":action,"session_ids":[chat]});
    if action == "rename" {
        arguments["title"] = "Renamed".into();
    }
    let spec = json!({"id":call,"name":MANAGE,"arguments":arguments});
    // The first round after a tool is the tool's description; let it pass.
    s.provider()?.hold_after_tool(&call).release();
    let gate = s.provider()?.hold_after_tool(&call);
    let turn =
        s.gw.say_turn(&chat, &format!("fixture-call:{spec}"))
            .await?;
    let result = until(async || {
        let requests = s.provider()?.requests();
        Ok(requests
            .iter()
            .find_map(|body| stub::output(body, &call))
            .ok_or_else(|| "no tool result".into()))
    })
    .await?;
    let row = &result["output"]["results"][0];
    assert_eq!(row["ok"], true, "{result}");
    assert_eq!(row["deferred"] == true, action != "rename", "{result}");
    let kept = session(&s, &chat).await.expect("chat row");
    assert_eq!(kept["archived"], false, "{kept}");
    Ok(Held {
        s,
        chat,
        turn,
        gate,
    })
}

/// Waits until the chat's App row satisfies `wanted`.
async fn row_becomes(
    s: &Scenario,
    chat: &str,
    wanted: impl Fn(Option<&Value>) -> bool,
) -> Result<(), HarnessError> {
    until(async || {
        let row = session(s, chat).await;
        Ok(wanted(row.as_ref())
            .then_some(())
            .ok_or_else(|| format!("{row:?}")))
    })
    .await
}

const QUEUED: &str = "List the open points";

async fn queue(s: &Scenario, chat: &str) -> Result<(), HarnessError> {
    let reply =
        s.gw.post(
            "/session-queue",
            json!({"chat_id":chat,"text":QUEUED,
                "client_message_id":uuid::Uuid::new_v4().to_string()}),
        )
        .await?;
    assert_eq!(reply.status, 202, "{}", reply.text);
    Ok(())
}

/// The turn of the queued message, once it has started.
async fn queued_turn(s: &Scenario, chat: &str) -> Result<String, HarnessError> {
    until(async || {
        let messages = s.gw.messages(chat).await?;
        Ok(messages
            .iter()
            .find(|row| row["role"] == "user" && row["text"] == QUEUED)
            .and_then(|row| row["turn_id"].as_str())
            .map(str::to_owned)
            .ok_or_else(|| format!("{messages:?}")))
    })
    .await
}

async fn settled(s: &Scenario) -> Result<(), HarnessError> {
    until(async || {
        let rows = pending(s)?;
        Ok((rows == 0)
            .then_some(())
            .ok_or_else(|| format!("{rows} pending")))
    })
    .await
}

/// The queued message waits in a paused queue until the user writes again.
async fn resume(s: &Scenario, chat: &str) -> Result<(), HarnessError> {
    let view =
        s.gw.get(&format!("/session-queue?session_id={chat}"))
            .await?;
    assert_eq!(view.data()["session_id"], chat, "{}", view.text);
    assert_eq!(view.data()["paused"], true, "{}", view.text);
    let waiting = view.data()["queued_messages"]
        .as_array()
        .expect("queued messages");
    assert_eq!(waiting.len(), 1, "{}", view.text);
    assert_eq!(waiting[0]["text"], QUEUED, "{}", view.text);
    assert_eq!(waiting[0]["turn_id"], Value::Null, "{}", view.text);
    let next = s.gw.say_turn(chat, "Close the day").await?;
    let queued = queued_turn(s, chat).await?;
    for turn in [queued, next] {
        delivered(s, chat, &turn).await?;
    }
    Ok(())
}

fn pending(s: &Scenario) -> Result<u64, HarnessError> {
    let db = rusqlite::Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
    Ok(db.query_row(
        "SELECT count(*) FROM app_session_deferred_actions",
        [],
        |row| row.get(0),
    )?)
}

#[tokio::test]
async fn ses_06_own_archive_runs_after_the_reply() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let Held {
        s,
        chat,
        turn,
        gate,
    } = held("SES-06-ARCHIVE", "archive").await?;
    gate.release();
    delivered(&s, &chat, &turn).await?;
    let messages = s.gw.messages(&chat).await?;
    assert!(
        messages.iter().any(|message| message["turn_id"] == turn
            && message["role"] == "assistant"
            && message["text"] == "Checked."),
        "{messages:?}"
    );
    row_becomes(&s, &chat, |row| {
        row.is_some_and(|row| row["archived"] == true)
    })
    .await?;
    s.finish().await
}

#[tokio::test]
async fn ses_06_own_delete_runs_after_the_reply() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let Held {
        s,
        chat,
        turn,
        gate,
    } = held("SES-06-DELETE", "delete").await?;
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
    row_becomes(&s, &chat, |row| row.is_none()).await?;
    s.finish().await
}

#[tokio::test]
async fn ses_06_reply_lost_in_a_restart_drops_the_action() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let Held {
        mut s,
        chat,
        turn,
        gate,
    } = held("SES-06-RESTART", "delete").await?;
    s.restart().await?;
    gate.release();
    // An interrupted reply is not resumed, so its action never runs.
    let ended =
        s.gw.wait_terminal(&chat, &turn, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&ended), "failed", "{ended}");
    until(async || {
        let rows = pending(&s)?;
        Ok((rows == 0)
            .then_some(())
            .ok_or_else(|| format!("{rows} pending")))
    })
    .await?;
    assert!(session(&s, &chat).await.is_some(), "{chat} is gone");
    s.finish().await
}

/// A reply waiting on a delete card, with its own chat's archive deferred.
async fn waiting_to_archive(s: &Scenario, own: &str, other: &str) -> Result<String, HarnessError> {
    let first = json!({"id":"self-archive","name":MANAGE,
        "arguments":{"action":"archive","session_ids":[own]}});
    let spec = json!({"id":"delete-other","name":MANAGE,
        "arguments":{"action":"delete","session_ids":[other]},"first":first});
    let turn = s.gw.say_turn(own, &format!("fixture-call:{spec}")).await?;
    let turn =
        s.gw.wait_turn(
            own,
            &turn,
            &["waiting_for_form", "failed", "delivered"],
            Duration::from_secs(30),
        )
        .await?;
    assert_eq!(turn_state(&turn), "waiting_for_form", "{turn}");
    let result = stub::result(s, "self-archive");
    let row = &result["output"]["results"][0];
    assert_eq!(row["ok"], true, "{result}");
    assert_eq!(row["deferred"], true, "{result}");
    Ok(turn_id_of(&turn).expect("turn id").into())
}

async fn assert_archive_pending(s: &Scenario, chat: &str) -> Result<(), HarnessError> {
    assert_eq!(pending(s)?, 1);
    let row = session(s, chat).await.expect("chat row");
    assert_eq!(row["archived"], false, "{row}");
    Ok(())
}

#[tokio::test]
async fn ses_06_own_archive_survives_a_restart() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = setup("SES-06-RESUME", Access::AskExceptReads).await?;
    let own = chat(&s, "Errand").await?;
    let other = chat(&s, "Old draft").await?;
    let turn = waiting_to_archive(&s, &own, &other).await?;
    assert_archive_pending(&s, &own).await?;
    s.restart().await?;
    assert_archive_pending(&s, &own).await?;
    approve(&s, &own, "allow", Some("once")).await?;
    delivered(&s, &own, &turn).await?;
    assert_eq!(session(&s, &other).await, None);
    row_becomes(&s, &own, |row| {
        row.is_some_and(|row| row["archived"] == true)
    })
    .await?;
    until(async || {
        let rows = pending(&s)?;
        Ok((rows == 0)
            .then_some(())
            .ok_or_else(|| format!("{rows} pending")))
    })
    .await?;
    let reply =
        s.gw.patch(&format!("/sessions/{own}"), json!({"archived":false}))
            .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    s.restart().await?;
    let row = session(&s, &own).await.expect("chat row");
    assert_eq!(row["archived"], false, "{row}");
    s.finish().await
}

#[tokio::test]
async fn ses_06_stopped_reply_drops_the_action() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let Held {
        s,
        chat,
        turn,
        gate,
    } = held("SES-06-STOP", "archive").await?;
    queue(&s, &chat).await?;
    let cancel =
        s.gw.post(&format!("/turns/{turn}/cancel"), json!({}))
            .await?;
    assert_eq!(cancel.status, 202, "{}", cancel.text);
    let ended =
        s.gw.wait_terminal(&chat, &turn, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&ended), "cancelled", "{ended}");
    gate.release();
    let next = s.gw.say_turn(&chat, "Close the day").await?;
    let queued = queued_turn(&s, &chat).await?;
    for turn in [queued, next] {
        delivered(&s, &chat, &turn).await?;
    }
    let row = session(&s, &chat).await.expect("chat row");
    assert_eq!(row["archived"], false, "{row}");
    assert_eq!(pending(&s)?, 0);
    s.finish().await
}

#[tokio::test]
async fn ses_06_rename_of_itself_runs_at_once() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let Held {
        s,
        chat,
        turn,
        gate,
    } = held("SES-06-RENAME", "rename").await?;
    let row = session(&s, &chat).await.expect("chat row");
    assert_eq!(row["title"], "Renamed", "{row}");
    gate.release();
    delivered(&s, &chat, &turn).await?;
    s.finish().await
}

#[tokio::test]
async fn ses_06_queued_messages_wait_after_own_archive() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let Held {
        s,
        chat,
        turn,
        gate,
    } = held("SES-06-QUEUE", "archive").await?;
    queue(&s, &chat).await?;
    gate.release();
    delivered(&s, &chat, &turn).await?;
    row_becomes(&s, &chat, |row| {
        row.is_some_and(|row| row["archived"] == true)
    })
    .await?;
    settled(&s).await?;
    // The queue view of an archived chat is general's: look for a started turn.
    let turns = s.gw.turns(&chat).await?;
    assert!(
        turns
            .iter()
            .all(|turn| TERMINAL.contains(&turn_state(turn))),
        "{turns:?}"
    );
    let messages = s.gw.messages(&chat).await?;
    assert!(
        messages.iter().all(|row| row["text"] != QUEUED),
        "{messages:?}"
    );
    let reply =
        s.gw.patch(&format!("/sessions/{chat}"), json!({"archived":false}))
            .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    resume(&s, &chat).await?;
    s.finish().await
}

#[tokio::test]
async fn ses_06_own_stop_runs_after_the_reply() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let Held {
        s,
        chat,
        turn,
        gate,
    } = held("SES-06-OWN-STOP", "stop").await?;
    queue(&s, &chat).await?;
    gate.release();
    delivered(&s, &chat, &turn).await?;
    settled(&s).await?;
    resume(&s, &chat).await?;
    s.finish().await
}
