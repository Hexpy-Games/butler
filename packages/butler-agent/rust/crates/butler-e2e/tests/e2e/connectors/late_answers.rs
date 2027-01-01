//! A turn that continues earlier work keeps that work's outside mark.
use super::card_answers::{CARD_ONLY, NOTICE, answered, questions, read, reads_back};
use super::read_outside::{fetch, respond as reading};
use super::results::{outward, request, scripted};
use super::*;
use crate::butler_step::{memory_text, step};
use crate::manage_chats::{
    access::{latest_turn, next_stopped},
    until,
};
use butler_e2e::e2e::{cassette::ResponseRecord, gateway::turn_state, scenario::Access};

const LIMIT: Duration = Duration::from_secs(30);

pub(super) fn asking(id: &str) -> Value {
    json!({"id":id,"name":"ask_user","arguments":questions()})
}

fn on(body: &Value, marker: &str, spec: &Value) -> Option<ResponseRecord> {
    if !request(body).contains(marker) {
        return Some(stub::answer());
    }
    scripted(body, spec)
}

pub(super) fn reads_then_asks(body: &Value) -> Option<ResponseRecord> {
    let mut ask = asking("ask");
    ask["first"] = fetch();
    on(body, "READ-THEN-ASK", &ask)
}

fn just_asks(body: &Value) -> Option<ResponseRecord> {
    on(body, "JUST-ASK", &asking("ask"))
}

fn busy(body: &Value) -> Option<ResponseRecord> {
    let mut act = outward();
    act["first"] = fetch();
    on(body, "BUSY-ACT", &act)
}

fn asks_again(body: &Value) -> Option<ResponseRecord> {
    scripted(body, &asking("ask-again"))
}

fn acts(body: &Value) -> Option<ResponseRecord> {
    scripted(body, &outward())
}

fn fetches(body: &Value) -> Option<ResponseRecord> {
    scripted(body, &fetch())
}

pub(super) async fn begin(name: &str) -> Result<Scenario, HarnessError> {
    setup(name)?.access(Access::Auto).start().await
}

pub(super) async fn pending(s: &Scenario, title: &str) -> Result<Value, HarnessError> {
    until(async || {
        let view = s.gw.get("/session-view?session_id=general").await?;
        let found = view.data()["pending_questions"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|question| question.to_string().contains(title))
            .cloned();
        Ok(found.ok_or_else(|| view.text.clone()))
    })
    .await
}

async fn put_off(s: &Scenario, turn: &str, question: &Value) -> Result<(), HarnessError> {
    crate::ask_user_support::reply(s, question, json!({"status":"deferred"})).await?;
    s.gw.wait_terminal("general", turn, LIMIT).await?;
    Ok(())
}

pub(super) async fn step_asks(
    s: &Scenario,
    text: &str,
    responder: fn(&Value) -> Option<ResponseRecord>,
) -> Result<(String, Value), HarnessError> {
    s.provider()?.set_chat_responder(responder);
    let waiting = step(s, "general", text, false).await?;
    assert_eq!(waiting["state"], "waiting_for_form", "setup: {waiting}");
    let turn = waiting["id"].as_str().unwrap().to_owned();
    let question = pending(s, "TITLE-7").await?;
    put_off(s, &turn, &question).await?;
    Ok((turn, question))
}

pub(super) async fn answer_later(
    s: &Scenario,
    question: &Value,
    responder: fn(&Value) -> Option<ResponseRecord>,
) -> Result<Value, HarnessError> {
    let before = latest_turn(s).await?["id"].clone();
    s.provider()?.set_chat_responder(responder);
    crate::ask_user_support::reply(s, question, answered(true)).await?;
    next_stopped(s, &before).await
}

pub(super) fn column(s: &Scenario, file: &str, query: &str) -> Result<String, HarnessError> {
    let db = rusqlite::Connection::open(s.sandbox.data.join(file))?;
    Ok(db.query_row(query, [], |row| row.get(0))?)
}

fn newest_request(s: &Scenario) -> Result<String, HarnessError> {
    let query = "SELECT id FROM conversation_messages WHERE role='user' ORDER BY seq DESC LIMIT 1";
    column(s, "runtime/conversation-store.sqlite", query)
}

async fn next_request(s: &Scenario) -> Result<String, HarnessError> {
    let from = s.provider()?.requests().len();
    s.provider()?.set_chat_responder(reads_back);
    s.turn("general", "NEXT-ONE What did we decide?").await?;
    Ok(s.provider()?.requests()[from..]
        .iter()
        .map(|body| body["input"].to_string())
        .find(|input| input.contains("NEXT-ONE"))
        .unwrap())
}

/// (a) The next typed turn is given the notice and the answer, and no card text.
pub(super) async fn next_turn(s: &Scenario, failed: &mut Vec<String>) -> Result<(), HarnessError> {
    let sent = next_request(s).await?;
    let mut wrong: Vec<_> = CARD_ONLY
        .iter()
        .filter(|shown| sent.contains(**shown))
        .copied()
        .collect();
    wrong.extend((!sent.contains(NOTICE)).then_some("no notice"));
    wrong.extend((!sent.contains("Question 1: option 1")).then_some("no answer line"));
    if !wrong.is_empty() {
        failed.push(format!("(a) {wrong:?}"));
    }
    Ok(())
}

async fn read_back(s: &Scenario, id: &str) -> Result<Value, HarnessError> {
    s.provider()?.set_chat_responder(reads_back);
    s.turn("general", &format!("READ-REPLY {id} please"))
        .await?;
    Ok(read(s, "reply"))
}

/// (b) Reading the turn's message back is marked as read from outside.
async fn reads_marked(
    s: &Scenario,
    id: &str,
    failed: &mut Vec<String>,
) -> Result<(), HarnessError> {
    let back = read_back(s, id).await?;
    if back["read_outside"] != true || !back["outside_content"].is_null() {
        failed.push(format!(
            "(b) read_outside={} outside_content={}",
            back["read_outside"], back["outside_content"]
        ));
    }
    Ok(())
}

/// (c) No card text is where memory learns from.
fn memory_clear(s: &Scenario, failed: &mut Vec<String>) {
    let memory = memory_text(s);
    let held: Vec<_> = CARD_ONLY
        .iter()
        .filter(|shown| memory.contains(**shown))
        .collect();
    if !held.is_empty() {
        failed.push(format!("(c) memory holds {held:?}"));
    }
}

/// (d) The lasting action of `turn` waits on one card.
pub(super) async fn one_card(
    s: &Scenario,
    turn: &Value,
    failed: &mut Vec<String>,
) -> Result<(), HarnessError> {
    let cards = s.gw.approval_requests("general").await?;
    if cards.len() != 1 {
        failed.push(format!(
            "(d) {} cards, turn {}",
            cards.len(),
            turn_state(turn)
        ));
    }
    Ok(())
}

#[tokio::test]
async fn late_answer_keeps_the_read_mark() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut failed = Vec::new();
    let s = begin("late-read").await?;
    let (_, question) = step_asks(&s, "READ-THEN-ASK", reads_then_asks).await?;
    let turn = answer_later(&s, &question, reads_back).await?;
    assert_eq!(turn_state(&turn), "delivered", "setup: {turn}");
    let id = newest_request(&s)?;
    next_turn(&s, &mut failed).await?;
    reads_marked(&s, &id, &mut failed).await?;
    memory_clear(&s, &mut failed);
    s.finish().await?;
    let s = begin("late-read-act").await?;
    let (_, question) = step_asks(&s, "READ-THEN-ASK", reads_then_asks).await?;
    let turn = answer_later(&s, &question, acts).await?;
    one_card(&s, &turn, &mut failed).await?;
    assert!(failed.is_empty(), "{failed:#?}");
    s.finish().await
}

#[tokio::test]
async fn second_late_answer_keeps_the_read_mark() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut failed = Vec::new();
    for act in [false, true] {
        let s = begin(&format!("late-twice-{act}")).await?;
        let (_, question) = step_asks(&s, "READ-THEN-ASK", reads_then_asks).await?;
        let turn = answer_later(&s, &question, asks_again).await?;
        assert_eq!(turn_state(&turn), "waiting_for_form", "setup: {turn}");
        let again = pending(&s, "TITLE-7").await?;
        put_off(&s, turn["id"].as_str().unwrap(), &again).await?;
        if act {
            let turn = answer_later(&s, &again, acts).await?;
            one_card(&s, &turn, &mut failed).await?;
        } else {
            let turn = answer_later(&s, &again, reads_back).await?;
            assert_eq!(turn_state(&turn), "delivered", "setup: {turn}");
            next_turn(&s, &mut failed).await?;
        }
        s.finish().await?;
    }
    assert!(failed.is_empty(), "{failed:#?}");
    Ok(())
}

async fn saved_without_delivery(s: &Scenario, which: &str) -> Result<(), HarnessError> {
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    db.execute_batch("DROP TRIGGER refuse_delivery")?;
    let (turn, noted): (String, bool) = db.query_row(
        &format!("SELECT turn_id, COALESCE(json_extract(context_json,'$.readOutside'),0)=1 FROM btcc_turns WHERE {which}"),
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    assert!(noted, "setup: the failed turn has no note");
    let first = column(
        s,
        "runtime/conversation-store.sqlite",
        &format!(
            "SELECT id FROM conversation_messages WHERE turn_id='{turn}' ORDER BY seq LIMIT 1"
        ),
    )?;
    let mut failed = Vec::new();
    reads_marked(s, &first, &mut failed).await?;
    assert!(failed.is_empty(), "{failed:#?}");
    Ok(())
}

fn refuse_delivery(s: &Scenario, when: &str) -> Result<(), HarnessError> {
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    db.execute_batch(&format!(
        "CREATE TRIGGER refuse_delivery BEFORE INSERT ON btcc_delivery_outbox {when} BEGIN SELECT RAISE(ABORT,'injected'); END;"
    ))?;
    Ok(())
}

async fn fails_to_save(
    name: &str,
    when: &str,
    text: &str,
    which: &str,
) -> Result<(), HarnessError> {
    let s = begin(name).await?;
    refuse_delivery(&s, when)?;
    s.provider()?.set_chat_responder(reading);
    step(&s, "general", text, false).await?;
    until(async || {
        let turns = s.gw.turns("general").await?;
        let failed = turns.iter().any(|turn| turn_state(turn) == "failed");
        Ok(failed.then_some(()).ok_or_else(|| format!("{turns:?}")))
    })
    .await?;
    saved_without_delivery(&s, which).await?;
    s.finish().await
}

#[tokio::test]
async fn a_result_turn_that_fails_to_save_keeps_the_read_mark() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let when = "WHEN (SELECT json_extract(context_json,'$.subsessionResult') FROM btcc_turns WHERE turn_id=NEW.turn_id) IS NOT NULL";
    let which = "json_extract(context_json,'$.subsessionResult') IS NOT NULL";
    fails_to_save("late-result-save", when, "DO-HAND", which).await
}

#[tokio::test]
async fn a_step_that_fails_to_save_keeps_the_read_mark() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    fails_to_save("late-step-save", "", "DO-FETCH", "1 ORDER BY rowid LIMIT 1").await
}

#[tokio::test]
async fn late_answer_turn_that_reads_is_left_out() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut failed = Vec::new();
    let s = begin("late-reads").await?;
    let (_, question) = step_asks(&s, "JUST-ASK", just_asks).await?;
    let turn = answer_later(&s, &question, fetches).await?;
    assert_eq!(turn_state(&turn), "delivered", "setup: {turn}");
    next_turn(&s, &mut failed).await?;
    assert!(failed.is_empty(), "{failed:#?}");
    s.finish().await
}

#[tokio::test]
async fn queued_late_answer_keeps_the_read_mark() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut failed = Vec::new();
    let s = begin("late-queued").await?;
    let (_, question) = step_asks(&s, "READ-THEN-ASK", reads_then_asks).await?;
    s.provider()?.set_chat_responder(busy);
    let accepted = s
        .gw
        .send_message(json!({"chat_id":"general","text":"BUSY-ACT","client_message_id":"busy"}))
        .await?;
    let waits = s.gw.accepted_turn(&accepted).await?;
    s.gw.wait_turn("general", &waits, &["waiting_for_form"], LIMIT)
        .await?;
    crate::ask_user_support::reply(&s, &question, answered(true)).await?;
    let queue = s.gw.get("/session-queue?chat_id=general").await?;
    let queued = queue.data()["queued_messages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|item| {
            item["text"]
                .as_str()
                .is_some_and(|text| text.starts_with("Answers to your deferred questions:"))
        })
        .cloned()
        .unwrap_or_else(|| panic!("setup: the answer is not queued: {}", queue.text));
    let catalog = s.gw.get("/model-catalog").await?;
    let model = catalog.data()["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|model| model["model_ref"].as_str())
        .find(|model| model.starts_with("openai/") && *model != s.model.model)
        .unwrap_or_else(|| panic!("setup: no second model: {}", catalog.text))
        .to_owned();
    let id = queued["id"].as_str().unwrap();
    let edit =
        s.gw.patch(&format!("/session-queue/{id}"), json!({"model":model}))
            .await?;
    assert_eq!(edit.status, 200, "setup: {}", edit.text);
    s.provider()?.set_chat_responder(reads_back);
    let cards = s.gw.approval_requests("general").await?;
    let card = cards[0]["request_ref"].as_str().unwrap();
    let deny = format!("/authority-requests/{card}/deny?session_id=general");
    let denied = s.gw.post(&deny, json!({})).await?;
    assert_eq!(denied.status, 202, "setup: {}", denied.text);
    s.gw.wait_terminal("general", &waits, LIMIT).await?;
    let turn = next_stopped(&s, &json!(waits)).await?;
    assert_eq!(turn_state(&turn), "delivered", "setup: {turn}");
    next_turn(&s, &mut failed).await?;
    assert!(failed.is_empty(), "{failed:#?}");
    s.finish().await
}

#[tokio::test]
async fn retried_late_answer_keeps_the_read_mark() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut failed = Vec::new();
    for act in [false, true] {
        let s = begin(&format!("late-retry-{act}")).await?;
        let (_, question) = step_asks(&s, "READ-THEN-ASK", reads_then_asks).await?;
        refuse_delivery(&s, "")?;
        let turn = answer_later(&s, &question, reads_back).await?;
        assert_eq!(turn_state(&turn), "failed", "setup: {turn}");
        let id = turn["id"].as_str().unwrap();
        rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?
            .execute_batch("DROP TRIGGER refuse_delivery")?;
        s.provider()?
            .set_chat_responder(if act { acts } else { reads_back });
        let retry = s.gw.post(&format!("/turns/{id}/retry"), json!({})).await?;
        assert_eq!(retry.status, 202, "setup: {}", retry.text);
        let turn =
            s.gw.wait_turn("general", id, &["delivered", "waiting_for_form"], LIMIT)
                .await?;
        if act {
            one_card(&s, &turn, &mut failed).await?;
        } else {
            next_turn(&s, &mut failed).await?;
        }
        s.finish().await?;
    }
    assert!(failed.is_empty(), "{failed:#?}");
    Ok(())
}

async fn unchanged(name: &str, typed: bool) -> Result<(), HarnessError> {
    for act in [false, true] {
        let s = begin(&format!("{name}-{act}")).await?;
        let question = if typed {
            s.provider()?.set_chat_responder(reads_then_asks);
            let accepted =
                s.gw.send_message(
                    json!({"chat_id":"general","text":"READ-THEN-ASK","client_message_id":name}),
                )
                .await?;
            let turn = s.gw.accepted_turn(&accepted).await?;
            s.gw.wait_turn("general", &turn, &["waiting_for_form"], LIMIT)
                .await?;
            let question = pending(&s, "TITLE-7").await?;
            put_off(&s, &turn, &question).await?;
            question
        } else {
            step_asks(&s, "JUST-ASK", just_asks).await?.1
        };
        let turn = answer_later(&s, &question, if act { acts } else { reads_back }).await?;
        assert_eq!(turn_state(&turn), "delivered", "{turn}");
        if act {
            assert_eq!(
                s.gw.approval_requests("general").await?,
                Vec::<Value>::new()
            );
        } else {
            let id = newest_request(&s)?;
            let sent = next_request(&s).await?;
            assert!(sent.contains("TITLE-7"), "{sent}");
            let back = read_back(&s, &id).await?;
            assert!(back["read_outside"].is_null(), "{back}");
            assert!(back["outside_content"].is_null(), "{back}");
        }
        s.finish().await?;
    }
    Ok(())
}

#[tokio::test]
async fn late_answer_without_reading_is_unchanged() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    unchanged("late-plain", false).await
}

#[tokio::test]
async fn late_answer_of_a_typed_turn_is_unchanged() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    unchanged("late-typed", true).await
}
