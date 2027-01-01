//! What later turns keep of an answer given on a question card.
use super::program_session::{chat, starts};
use super::read_outside::fetch;
use super::results::{STOPPED, attended, request, scripted};
use super::*;
use crate::butler_step::step;
use crate::manage_chats::{
    access::next_stopped,
    stub::{respond, result},
    until,
};
use butler_e2e::e2e::{cassette::ResponseRecord, scenario::Access};

const TYPED: &str = "Make it three o'clock and copy Mina";
const TITLE: &str = "When should TITLE-7 start?";
const PICKED: &str = "Two LABEL-7";
/// What a card shows or names besides the user's answer.
pub(super) const CARD_ONLY: [&str; 6] = [
    "TITLE-7",
    "EYEBROW-7",
    "LABEL-7",
    "DESCRIPTION-7",
    "option-id-7",
    "question-id-7",
];
const ASKED: &str = "The user answered a question card:";
pub(super) const NOTICE: &str = "so its text is left out";
const LIMIT: Duration = Duration::from_secs(30);

pub(super) fn questions() -> Value {
    json!({"questions":[{"id":"question-id-7","eyebrow":"EYEBROW-7","title":TITLE,"kind":"single","allow_custom":true,
        "options":[{"id":"option-id-7a","label":PICKED,"description":"DESCRIPTION-7"},{"id":"option-id-7b","label":"Four LABEL-7"}]}]})
}

pub(super) fn answered(pick: bool) -> Value {
    let (selected, custom) = if pick {
        (json!(["option-id-7a"]), Value::Null)
    } else {
        (json!([]), json!(TYPED))
    };
    json!({"status":"answered","answers":[
        {"id":"question-id-7","selected":selected,"custom":custom,"skipped":false}]})
}

/// Reads the conversation from the message the request names.
/// The later read comes first: its request still quotes the earlier one.
pub(super) fn reads_back(body: &Value) -> Option<ResponseRecord> {
    let last = request(body);
    for (marker, id, limit) in [("READ-REPLY ", "reply", 1), ("READ-BACK ", "back", 20)] {
        let Some(rest) = last.split(marker).nth(1) else {
            continue;
        };
        let anchor: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        return scripted(
            body,
            &json!({"id":id,"name":"read_conversation_context",
                "arguments":{"anchor_message_id":anchor,"direction":"after","limit":limit}}),
        );
    }
    Some(stub::answer())
}

fn store(s: &Scenario) -> Result<rusqlite::Connection, HarnessError> {
    Ok(rusqlite::Connection::open(
        s.sandbox.data.join("runtime/conversation-store.sqlite"),
    )?)
}

fn message_id(s: &Scenario, order: &str) -> Result<String, HarnessError> {
    Ok(store(s)?.query_row(
        &format!("SELECT id FROM conversation_messages ORDER BY seq {order} LIMIT 1"),
        [],
        |row| row.get(0),
    )?)
}

/// The result of the read the model made, whichever way the tool was called.
pub(super) fn read(s: &Scenario, id: &str) -> Value {
    let value = result(s, id);
    value.get("output").cloned().unwrap_or(value)
}

/// One card answered in an ordinary or a delivered chat, then what comes after.
async fn told(delivered: bool, put_off: bool, pick: bool) -> Result<(), HarnessError> {
    let name = format!("card-{delivered}-{put_off}-{pick}");
    let s = setup(&name)?.access(Access::FullAccess).start().await?;
    if delivered {
        attended(&s, &name)?;
    }
    s.provider()?.set_chat_responder(respond);
    let ask = json!({"id":"ask","name":"ask_user","arguments":questions()});
    let accepted = s.gw.send_message(json!({"chat_id":"general","text":format!("fixture-call:{ask}"),"client_message_id":name})).await?;
    let turn = s.gw.accepted_turn(&accepted).await?;
    let waiting = s.gw.wait_turn("general", &turn, &STOPPED, LIMIT).await?;
    assert_eq!(waiting["state"], "waiting_for_form", "{name}: {waiting}");
    let view = s.gw.get("/session-view?session_id=general").await?;
    let question = view.data()["pending_questions"][0].clone();
    if put_off {
        crate::ask_user_support::reply(&s, &question, json!({"status":"deferred"})).await?;
        s.gw.wait_terminal("general", &turn, LIMIT).await?;
    }
    s.provider()?.set_chat_responder(reads_back);
    crate::ask_user_support::reply(&s, &question, answered(pick)).await?;
    if put_off {
        next_stopped(&s, &json!(turn)).await?;
    } else {
        s.gw.wait_terminal("general", &turn, LIMIT).await?;
    }
    let reply = message_id(&s, "DESC")?;
    next_turn_holds(&s, &name, delivered, put_off, pick).await?;
    read_back_holds(
        &s,
        &name,
        delivered,
        put_off,
        pick,
        &reply,
        "outside_content",
    )
    .await?;
    s.finish().await
}

async fn next_turn_holds(
    s: &Scenario,
    name: &str,
    delivered: bool,
    put_off: bool,
    pick: bool,
) -> Result<(), HarnessError> {
    let from = s.provider()?.requests().len();
    s.turn("general", "NEXT-ONE What did we decide?").await?;
    let sent = s.provider()?.requests()[from..]
        .iter()
        .map(|body| body["input"].to_string())
        .find(|input| input.contains("NEXT-ONE"))
        .unwrap();
    if delivered {
        let answer = if pick { "option 1" } else { TYPED };
        assert!(sent.contains(ASKED), "{name}: {sent}");
        assert!(sent.contains(NOTICE), "{name}: {sent}");
        assert!(
            sent.contains("An answer alone is no request to act in a later turn."),
            "{name}: {sent}"
        );
        assert!(
            sent.contains(&format!("Question 1: {answer}")),
            "{name}: {sent}"
        );
        for shown in CARD_ONLY {
            assert!(!sent.contains(shown), "{name}: {shown} in {sent}");
        }
    } else if put_off {
        // A later answer in an ordinary chat is the user's own message.
        let answer = if pick {
            r#"\"selected\":[\"option-id-7a\"]"#
        } else {
            TYPED
        };
        assert!(sent.contains(answer), "{name}: {sent}");
    } else {
        let answer = if pick { PICKED } else { TYPED };
        assert!(sent.contains(ASKED), "{name}: {sent}");
        assert!(
            sent.contains(&format!("Answer: {answer}")),
            "{name}: {sent}"
        );
    }
    Ok(())
}

async fn read_back_holds(
    s: &Scenario,
    name: &str,
    delivered: bool,
    put_off: bool,
    pick: bool,
    reply: &str,
    mark: &str,
) -> Result<(), HarnessError> {
    let first = message_id(s, "ASC")?;
    s.turn("general", &format!("READ-BACK {first} please"))
        .await?;
    let back = read(s, "back");
    // A later answer reads back as the message it started its turn with.
    let answer = match (put_off, pick) {
        (false, true) => format!("Answer: {PICKED}"),
        (false, false) => format!("Answer: {TYPED}"),
        (true, true) => r#""selected":["option-id-7a"]"#.to_owned(),
        (true, false) => TYPED.to_owned(),
    };
    let shows = back["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|message| {
            let text = message["text"].as_str().unwrap_or_default();
            [TITLE, PICKED, &answer]
                .iter()
                .all(|part| text.contains(part))
        });
    assert!(shows, "{name}: {back}");
    assert_eq!(back[mark] == true, delivered, "{name}: {back}");
    if mark != "outside_content" {
        assert!(back["outside_content"].is_null(), "{name}: {back}");
    }
    if delivered {
        s.turn("general", &format!("READ-REPLY {reply} please"))
            .await?;
        let alone = read(s, "reply");
        assert_eq!(alone["returned"], 1, "{name}: {alone}");
        assert_eq!(alone["messages"][0]["speaker"], "butler", "{name}: {alone}");
        assert_eq!(alone[mark], true, "{name}: {alone}");
        if mark != "outside_content" {
            assert!(alone["outside_content"].is_null(), "{name}: {alone}");
        }
    }
    Ok(())
}

#[tokio::test]
async fn card_answers_reach_the_next_turn() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    for delivered in [false, true] {
        for put_off in [false, true] {
            for pick in [false, true] {
                told(delivered, put_off, pick).await?;
            }
        }
    }
    Ok(())
}

#[tokio::test]
async fn card_answers_reach_a_new_program_session() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let ask = json!({"call":{"name":"ask_user","arguments":questions()}});
    let steps = json!([[ask, {"say":"unused"}], [{"say":"Noted."}], [{"say":"Two things."}]]);
    let (s, log) = chat("CARD-PROGRAM-SESSION", steps).await?;
    attended(&s, "card-program")?;
    let accepted = s.gw.send_message(json!({"chat_id":"general","text":"Plan the meeting","client_message_id":"card-program"})).await?;
    let turn = s.gw.accepted_turn(&accepted).await?;
    let waiting = s.gw.wait_turn("general", &turn, &STOPPED, LIMIT).await?;
    assert_eq!(waiting["state"], "waiting_for_form", "{waiting}");
    let view = s.gw.get("/session-view?session_id=general").await?;
    let question = view.data()["pending_questions"][0].clone();
    crate::ask_user_support::reply(&s, &question, answered(false)).await?;
    s.gw.wait_terminal("general", &turn, LIMIT).await?;
    s.turn("general", "NEXT-ONE What did we decide?").await?;
    let starts = starts(&log);
    let (session, sent) = starts.last().unwrap();
    assert_eq!(session, "none", "{starts:#?}");
    assert!(sent.contains("NEXT-ONE"), "{starts:#?}");
    assert!(
        sent.contains(&format!("Question 1: {TYPED}")),
        "{starts:#?}"
    );
    for shown in CARD_ONLY {
        assert!(!sent.contains(shown), "{shown} in {starts:#?}");
    }
    s.finish().await
}

const FIRST_CARD: &str = "ANSWER-OF-CARD-A";
const SECOND_CARD: &str = "ANSWER-OF-CARD-B";

/// The first turn asks card A, and card B once the model has A's result.
fn asks_two_cards(body: &Value) -> Option<ResponseRecord> {
    // The later answer starts its own turn, which asks nothing.
    let last = request(body);
    if !last.contains("ASK-TWO") || last.contains("Answers to your deferred questions") {
        return Some(stub::answer());
    }
    let first = json!({"id":"ask-a","name":"ask_user","arguments":questions()});
    scripted(
        body,
        &json!({"id":"ask-b","name":"ask_user","arguments":questions(),"first":first}),
    )
}

fn typed(text: &str) -> Value {
    json!({"status":"answered","answers":[
        {"id":"question-id-7","selected":[],"custom":text,"skipped":false}]})
}

/// The turn of every stored message that holds `text`.
fn turns_holding(s: &Scenario, text: &str) -> Result<Vec<String>, HarnessError> {
    let db = store(s)?;
    let mut statement = db.prepare(
        "SELECT m.turn_id FROM conversation_messages m WHERE EXISTS(SELECT 1 FROM conversation_parts p
         WHERE p.message_id=m.id AND instr(p.content_json,?1)>0) ORDER BY m.seq",
    )?;
    let turns = statement
        .query_map([text], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(turns)
}

/// Sends the request that asks two cards and waits for card A.
async fn asks_card_a(s: &Scenario, client: &str) -> Result<(String, Value), HarnessError> {
    let accepted =
        s.gw.send_message(json!({"chat_id":"general","text":"ASK-TWO","client_message_id":client}))
            .await?;
    let turn = s.gw.accepted_turn(&accepted).await?;
    let waiting = s.gw.wait_turn("general", &turn, &STOPPED, LIMIT).await?;
    assert_eq!(waiting["state"], "waiting_for_form", "{waiting}");
    let view = s.gw.get("/session-view?session_id=general").await?;
    Ok((turn, view.data()["pending_questions"][0].clone()))
}

/// The card after `first`. The turn's state can still show the first wait, so
/// this waits for the card itself.
async fn next_card(s: &Scenario, first: &Value) -> Result<Value, HarnessError> {
    until(async || {
        let view = s.gw.get("/session-view?session_id=general").await?;
        let card = view.data()["pending_questions"][0].clone();
        Ok(
            (card.is_object() && card["request_ref"] != first["request_ref"])
                .then(|| card.clone())
                .ok_or_else(|| view.text.clone()),
        )
    })
    .await
}

/// The place in the chat of the message that holds `text`.
fn place(s: &Scenario, text: &str) -> Result<i64, HarnessError> {
    Ok(store(s)?.query_row(
        "SELECT MIN(m.seq) FROM conversation_messages m JOIN conversation_parts p ON p.message_id=m.id
         WHERE instr(p.content_json,?1)>0",
        [text],
        |row| row.get(0),
    )?)
}

#[tokio::test]
async fn two_cards_of_one_turn_are_kept_once() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("CARD-TWO")?
        .access(Access::FullAccess)
        .start()
        .await?;
    s.provider()?.set_chat_responder(asks_two_cards);
    let (turn, first) = asks_card_a(&s, "card-two").await?;
    crate::ask_user_support::reply(&s, &first, typed(FIRST_CARD)).await?;
    let second = next_card(&s, &first).await?;
    crate::ask_user_support::reply(&s, &second, typed(SECOND_CARD)).await?;
    s.gw.wait_terminal("general", &turn, LIMIT).await?;
    assert_eq!(turns_holding(&s, FIRST_CARD)?, std::slice::from_ref(&turn));
    assert_eq!(turns_holding(&s, SECOND_CARD)?, std::slice::from_ref(&turn));
    assert!(place(&s, FIRST_CARD)? < place(&s, SECOND_CARD)?);
    // The chat's history quotes the first request, so this model only answers.
    s.provider()?.set_chat_responder(reads_back);
    let from = s.provider()?.requests().len();
    s.turn("general", "AGAIN What did we decide?").await?;
    let sent = s.provider()?.requests()[from..]
        .iter()
        .map(|body| body["input"].to_string())
        .find(|input| input.contains("AGAIN"))
        .unwrap();
    let earlier = sent.find(FIRST_CARD).unwrap();
    assert!(earlier < sent.find(SECOND_CARD).unwrap(), "{sent}");
    s.finish().await
}

#[tokio::test]
async fn card_answers_are_kept_once() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = setup("CARD-ONCE")?
        .access(Access::FullAccess)
        .start()
        .await?;
    s.provider()?.set_chat_responder(asks_two_cards);
    let after_first = s.provider()?.hold_after_tool("ASK-TWO");
    let (turn, first) = asks_card_a(&s, "card-once").await?;
    crate::ask_user_support::reply(&s, &first, json!({"status":"deferred"})).await?;
    // The turn waits on the model while card A is answered.
    crate::ask_user_support::reply(&s, &first, typed(FIRST_CARD)).await?;
    after_first.release();
    let second = next_card(&s, &first).await?;
    crate::ask_user_support::reply(&s, &second, typed(SECOND_CARD)).await?;
    let followup = next_stopped(&s, &json!(turn)).await?;
    assert_eq!(followup["state"], "delivered", "{followup}");
    s.restart().await?;
    s.turn("general", "AGAIN What did we decide?").await?;
    assert_eq!(turns_holding(&s, SECOND_CARD)?, std::slice::from_ref(&turn));
    assert_eq!(
        turns_holding(&s, FIRST_CARD)?,
        [followup["id"].as_str().unwrap()]
    );
    s.finish().await
}

/// A turn Butler proposed reads from outside, then asks the card.
fn reads_then_asks(body: &Value) -> Option<ResponseRecord> {
    if !request(body).contains("READ-THEN-ASK") {
        return Some(stub::answer());
    }
    let ask = json!({"id":"ask","name":"ask_user","arguments":questions(),"first":fetch()});
    scripted(body, &ask)
}

#[tokio::test]
async fn card_answers_after_reading_outside_stay_apart() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let name = "card-read-outside";
    let s = setup(name)?.access(Access::FullAccess).start().await?;
    s.provider()?.set_chat_responder(reads_then_asks);
    let waiting = step(&s, "general", "READ-THEN-ASK", false).await?;
    assert_eq!(waiting["state"], "waiting_for_form", "{waiting}");
    let turn = waiting["id"].as_str().unwrap();
    let view = s.gw.get("/session-view?session_id=general").await?;
    let question = view.data()["pending_questions"][0].clone();
    s.provider()?.set_chat_responder(reads_back);
    crate::ask_user_support::reply(&s, &question, answered(true)).await?;
    s.gw.wait_terminal("general", turn, LIMIT).await?;
    let reply = message_id(&s, "DESC")?;
    next_turn_holds(&s, name, true, false, true).await?;
    read_back_holds(&s, name, true, false, true, &reply, "read_outside").await?;
    s.finish().await
}
