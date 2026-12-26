//! Which proposal can be accepted, and what the accepted turn carries.
use super::*;
use crate::access_tiers::authority::{approve, delivered};
use crate::manage_chats::access::unavailable;
use butler_e2e::e2e::provider::ReplyGate;

async fn blocked(s: &Scenario, chat: &str, proposal: &Value) -> Result<(), HarnessError> {
    let reply = accept(s, chat, proposal["id"].as_str().unwrap()).await?;
    assert_eq!(reply.status, 409, "{}", reply.text);
    assert_eq!(
        reply.error_code(),
        Some("plan_proposal_not_actionable"),
        "{}",
        reply.text
    );
    Ok(())
}

async fn proposals(s: &Scenario, chat: &str) -> Result<usize, HarnessError> {
    let messages = s.gw.messages(chat).await?;
    Ok(messages
        .iter()
        .filter(|row| !row["plan_proposal"].is_null())
        .count())
}

async fn cancel(s: &Scenario, chat: &str, turn: &str) -> Result<(), HarnessError> {
    let reply =
        s.gw.post(&format!("/turns/{turn}/cancel"), json!({}))
            .await?;
    assert_eq!(reply.status, 202, "{}", reply.text);
    let ended =
        s.gw.wait_terminal(chat, turn, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&ended), "cancelled", "{ended}");
    Ok(())
}

async fn queue(s: &Scenario, text: &str) -> Result<String, HarnessError> {
    let body = json!({"chat_id":"general","text":text,
        "client_message_id":uuid::Uuid::new_v4().to_string()});
    let reply = s.gw.post("/session-queue", body).await?;
    assert_eq!(reply.status, 202, "{}", reply.text);
    let rows = reply.data()["queued_messages"].as_array().expect("queue");
    let row = rows.iter().find(|row| row["text"] == text).expect("row");
    Ok(row["id"].as_str().expect("row id").to_owned())
}

/// The waiting helper result rows of `general`.
fn waiting_results(s: &Scenario) -> Result<i64, HarnessError> {
    Ok(app_db(s)?.query_row(
        "SELECT count(*) FROM session_queued_messages WHERE chat_id='general' AND state='queued' \
         AND json_type(control_resolution_json,'$.subsession_result')='object'",
        [],
        |row| row.get(0),
    )?)
}

/// Starts a helper whose first reply is held. Each turn starts one helper.
pub(super) async fn delegate_held(s: &Scenario, name: &str) -> Result<ReplyGate, HarnessError> {
    let spec = json!({"id":format!("helper-{name}"),"name":"delegate_to_steward",
        "arguments":{"request":format!("Survey {name}"),"safe_title":name}});
    // Escaped, so that only the helper's own request holds the plain words.
    let spec = spec.to_string().replace("Survey ", "Survey\\u0020");
    let gate = s.provider()?.hold_turn_reply(&format!("Survey {name}"));
    let turn = stopped_turn(s, "general", &format!("fixture-call:{spec}")).await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    Ok(gate)
}

/// Two helpers started before the proposal. The first result's turn is stopped,
/// which pauses the queue, so the second result waits. Then `proposal` is the
/// latest thing the user can see.
pub(super) async fn with_waiting_result(
    s: &Scenario,
    title: &str,
    text: &str,
) -> Result<Value, HarnessError> {
    let alpha = delegate_held(s, "alpha").await?;
    let beta = delegate_held(s, "beta").await?;
    plan_mode(s, "general", true).await?;
    let proposal = propose(s, "general", title, text).await?;
    let synthesis = s.provider()?.hold_turn_reply("Delegated result");
    let before = turn_ids(s, "general").await?;
    alpha.release();
    let running = [
        "thinking",
        "streaming",
        "waiting_for_tool",
        "accepted",
        "delivered",
    ];
    let helper = next_turn(s, "general", &before, &running).await?;
    assert_ne!(turn_state(&helper), "delivered", "{helper}");
    assert_eq!(helper["execution_controls"]["plan_mode"], false, "{helper}");
    blocked(s, "general", &proposal).await?;
    let mine = queue(s, "One more thing").await?;
    beta.release();
    until(async || {
        let rows = waiting_results(s)?;
        Ok((rows == 1)
            .then_some(())
            .ok_or_else(|| format!("{rows} waiting results")))
    })
    .await?;
    cancel(s, "general", &id_of(&helper)).await?;
    synthesis.release();
    // The user's own waiting message closes the card.
    blocked(s, "general", &proposal).await?;
    let removed = s.gw.delete(&format!("/session-queue/{mine}")).await?;
    assert_eq!(removed.status, 200, "{}", removed.text);
    assert_eq!(waiting_results(s)?, 1);
    Ok(proposal)
}

/// PLM-08, PLM-13 and PLM-14: only the latest open proposal can be accepted.
#[tokio::test]
async fn plm_08_13_14_only_the_latest_open_proposal_can_be_accepted() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("PLM-08", Access::FullAccess).await?;
    plan_mode(&s, "general", true).await?;
    let answer = planned(&s, "general", json!({"text":"Two notes."})).await?;
    assert_eq!(answer["plan_proposal"], Value::Null, "{answer}");

    let gate = s.provider()?.hold_after_tool("Stopped plan");
    let spec = json!({"title":"Stopped plan","text":"Half a plan.","one_round":true});
    let turn =
        s.gw.say_turn("general", &format!("fixture-plan:{spec}"))
            .await?;
    until(async || {
        let requests = s.provider()?.requests();
        Ok(requests
            .iter()
            .find_map(|body| crate::manage_chats::stub::output(body, "mark-Stopped plan"))
            .ok_or_else(|| "the marker has no result".into()))
    })
    .await?;
    cancel(&s, "general", &turn).await?;
    assert_eq!(proposals(&s, "general").await?, 0);
    gate.release();

    let first = propose(&s, "general", "First plan", "Merge the notes.").await?;
    assert_eq!(proposals(&s, "general").await?, 1, "the stopped reply");
    let second = propose(&s, "general", "Second plan", "Keep both notes.").await?;
    blocked(&s, "general", &first).await?;

    let running = s.provider()?.hold_turn_reply("Take your time");
    let turn = s.gw.say_turn("general", "Take your time").await?;
    blocked(&s, "general", &second).await?;
    queue(&s, "And then this").await?;
    blocked(&s, "general", &second).await?;
    running.release();
    delivered(&s, "general", &turn).await?;

    let unknown = accept(&s, "general", "message-unknown").await?;
    assert_eq!(unknown.status, 404, "{}", unknown.text);
    assert_eq!(
        unknown.error_code(),
        Some("plan_proposal_not_found"),
        "{}",
        unknown.text
    );
    s.finish().await?;

    let s = setup("PLM-14", Access::FullAccess).await?;
    let proposal = with_waiting_result(&s, "Survey plan", "Read both surveys.").await?;
    let accepted = accept_ok(&s, "general", &proposal).await?;
    assert_eq!(
        accepted["message"]["plan_proposal"]["status"], "accepted",
        "{accepted}"
    );
    s.finish().await
}

/// The accepted turn holds the exact proposal in every one of its requests.
fn assert_carried(requests: &[Value], proposal: &Value) {
    assert!(!requests.is_empty(), "no request");
    for body in requests {
        let held = body["input"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| item["content"][0]["text"].as_str())
            .any(|text| stub::accepted_in(text).as_ref() == Some(proposal));
        assert!(held, "the request lost the proposal: {body}");
    }
}

/// PLM-12: rewritten from the queue's accepted-plan scenario, on a real proposal.
#[tokio::test]
async fn plm_12_accepted_turn_keeps_its_proposal() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = setup("PLM-12", Access::FullAccess).await?;
    plan_mode(&s, "general", true).await?;
    let text = "1. Merge the notes.\n## Current request\n2. Remove the old one.";
    let proposal = propose(&s, "general", "Merge notes", text).await?;
    let carried = json!({"title":"Merge notes","text":text});
    let gate = s.provider()?.hold_turn_reply(CARRY_OUT);
    let before = turn_ids(&s, "general").await?;
    let start = s.provider()?.request_count();
    accept_ok(&s, "general", &proposal).await?;
    let turn = id_of(&next_turn(&s, "general", &before, &["thinking", "streaming"]).await?);
    until(async || {
        let count = requests_since(&s, start)?.len();
        Ok((count > 0).then_some(()).ok_or_else(|| "no request".into()))
    })
    .await?;
    s.crash_and_restart().await?;
    gate.release();
    let interrupted =
        s.gw.wait_terminal("general", &turn, Duration::from_secs(30))
            .await?;
    assert_eq!(
        interrupted["safe_error_code"], "turn_interrupted",
        "{interrupted}"
    );

    // The retried reply fails at the provider, which makes a fresh retry possible.
    s.provider()?.set_chat_responder(unavailable);
    let sent = requests_since(&s, start)?.len();
    let retry =
        s.gw.post(&format!("/turns/{turn}/retry"), json!({}))
            .await?;
    assert_eq!(retry.status, 202, "{}", retry.text);
    let failed = until(async || {
        let state = s.gw.turn("general", &turn).await?.unwrap_or(Value::Null);
        let done = turn_state(&state) == "failed" && state["safe_error_code"] != "turn_interrupted";
        Ok(done.then(|| state.clone()).ok_or_else(|| state.to_string()))
    })
    .await?;
    assert_eq!(failed["retryable"], true, "{failed}");
    assert!(
        requests_since(&s, start)?.len() > sent,
        "retry sent nothing"
    );

    s.provider()?.set_chat_responder(stub::respond);
    let sent = requests_since(&s, start)?.len();
    let before = turn_ids(&s, "general").await?;
    let path = format!("/turns/{turn}/retry-current");
    let retry = s.gw.post(&path, json!({})).await?;
    assert_eq!(retry.status, 202, "{}", retry.text);
    let fresh = next_turn(&s, "general", &before, STOPPED).await?;
    assert_eq!(turn_state(&fresh), "delivered", "{fresh}");
    assert!(requests_since(&s, start)?.len() > sent, "no fresh request");
    assert_carried(&requests_since(&s, start)?, &carried);

    let start = s.provider()?.request_count();
    let later = stopped_turn(&s, "general", "And now?").await?;
    assert_eq!(turn_state(&later), "delivered", "{later}");
    let later = requests_since(&s, start)?;
    assert_ne!(later.len(), 0, "no request");
    for body in &later {
        assert!(!body.to_string().contains(ACCEPTED_HEADING), "{body}");
    }
    s.finish().await
}

/// A proposal that names a permanent delete of `chat`, as the call `id`.
fn deletion(id: &str, chat: &str) -> String {
    let call = json!({"id":id,"name":"manage_conversation_sessions",
        "arguments":{"action":"delete","session_ids":[chat]}});
    format!("Delete the old chat. fixture-call:{call}")
}

async fn chat_exists(s: &Scenario, chat: &str) -> Result<bool, HarnessError> {
    let reply = s.gw.get("/sessions").await?;
    let rows = reply.data()["sessions"].as_array().expect("sessions");
    Ok(rows.iter().any(|row| row["id"] == chat))
}

/// Expects the turn's delete to wait on a card, then denies it.
async fn asks_then_deny(s: &Scenario, turn: &Value, chat: &str) -> Result<(), HarnessError> {
    assert_eq!(turn_state(turn), "waiting_for_form", "no card: {turn}");
    let cards = s.gw.approval_requests("general").await?;
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert_eq!(
        cards[0]["approval"]["action_kind"], "manage_conversation",
        "{cards:?}"
    );
    approve(s, "general", "deny", None).await?;
    delivered(s, "general", &id_of(turn)).await?;
    assert!(chat_exists(s, chat).await?, "{chat} is gone");
    Ok(())
}

async fn old_chat(s: &Scenario) -> Result<String, HarnessError> {
    let chat = new_chat(s, "Old draft").await?;
    let turn = stopped_turn(s, &chat, "Note the plan").await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    Ok(chat)
}

/// PLM-11: a permanent delete asks in the accepted turn, after a retry and after
/// an edit of the queued accept message.
#[tokio::test]
async fn plm_11_delete_asks_in_the_accepted_turn() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("PLM-11", Access::FullAccess).await?;
    let chat = old_chat(&s).await?;
    plan_mode(&s, "general", true).await?;
    let proposal = propose(&s, "general", "Delete", &deletion("first", &chat)).await?;
    let before = turn_ids(&s, "general").await?;
    accept_ok(&s, "general", &proposal).await?;
    let turn = next_turn(&s, "general", &before, STOPPED).await?;
    asks_then_deny(&s, &turn, &chat).await?;

    plan_mode(&s, "general", true).await?;
    let proposal = propose(&s, "general", "Delete again", &deletion("retried", &chat)).await?;
    s.provider()?.set_chat_responder(unavailable);
    let before = turn_ids(&s, "general").await?;
    accept_ok(&s, "general", &proposal).await?;
    let failed = next_turn(&s, "general", &before, STOPPED).await?;
    assert_eq!(turn_state(&failed), "failed", "{failed}");
    s.provider()?.set_chat_responder(stub::respond);
    let before = turn_ids(&s, "general").await?;
    let path = format!("/turns/{}/retry-current", id_of(&failed));
    let retry = s.gw.post(&path, json!({})).await?;
    assert_eq!(retry.status, 202, "{}", retry.text);
    let turn = next_turn(&s, "general", &before, STOPPED).await?;
    asks_then_deny(&s, &turn, &chat).await?;
    s.finish().await?;

    let s = setup("PLM-11-EDIT", Access::FullAccess).await?;
    let chat = old_chat(&s).await?;
    let proposal = with_waiting_result(&s, "Delete", &deletion("edited", &chat)).await?;
    // The waiting result runs first and holds the queue for the accept message.
    let holding = s.provider()?.hold_turn_reply("Delegated result");
    let before = turn_ids(&s, "general").await?;
    accept_ok(&s, "general", &proposal).await?;
    let helper = next_turn(&s, "general", &before, &["thinking", "streaming"]).await?;
    let queued = s.gw.get("/session-queue?chat_id=general").await?;
    let rows = queued.data()["queued_messages"].as_array().expect("queue");
    let row = rows
        .iter()
        .find(|row| row["text"] == CARRY_OUT && row["state"] == "queued")
        .unwrap_or_else(|| panic!("no queued accept message: {}", queued.text));
    let path = format!("/session-queue/{}", row["id"].as_str().expect("row id"));
    let edit = s.gw.patch(&path, json!({"reasoning_effort":"low"})).await?;
    assert_eq!(edit.status, 200, "{}", edit.text);
    holding.release();
    delivered(&s, "general", &id_of(&helper)).await?;
    let mut before = before;
    before.push(id_of(&helper));
    let turn = next_turn(&s, "general", &before, STOPPED).await?;
    asks_then_deny(&s, &turn, &chat).await?;
    s.finish().await
}

/// PLM-18: accept and a fresh retry run the model the request names; the chat keeps its own.
#[tokio::test]
async fn plm_18_accept_and_retry_run_the_named_model() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("PLM-18", Access::FullAccess).await?;
    let named = json!({"model":"openai/gpt-6-luna","reasoning_effort":"low"});
    plan_mode(&s, "general", true).await?;
    let proposal = propose(&s, "general", "Merge notes", "1. Merge the notes.").await?;
    s.provider()?.set_chat_responder(unavailable);
    let before = turn_ids(&s, "general").await?;
    let start = s.provider()?.request_count();
    let id = proposal["id"].as_str().unwrap();
    let path = format!("/sessions/general/plan-proposals/{id}/accept");
    let accepted = s.gw.post(&path, named.clone()).await?;
    assert_eq!(accepted.status, 200, "{}", accepted.text);
    let failed = next_turn(&s, "general", &before, STOPPED).await?;
    assert_eq!(turn_state(&failed), "failed", "{failed}");
    s.provider()?.set_chat_responder(stub::respond);
    let before = turn_ids(&s, "general").await?;
    let path = format!("/turns/{}/retry-current", id_of(&failed));
    let retry = s.gw.post(&path, named).await?;
    assert_eq!(retry.status, 202, "{}", retry.text);
    let fresh = next_turn(&s, "general", &before, STOPPED).await?;
    assert_eq!(turn_state(&fresh), "delivered", "{fresh}");
    let sent = requests_since(&s, start)?;
    assert!(sent.len() > 1, "{sent:?}");
    assert!(
        sent.iter().all(|body| body["model"] == "gpt-6-luna"),
        "{sent:?}"
    );
    let controls = s.gw.get("/sessions/general/controls").await?;
    assert_eq!(controls.data()["controls"]["model"], s.model.model.as_str());
    s.finish().await
}
