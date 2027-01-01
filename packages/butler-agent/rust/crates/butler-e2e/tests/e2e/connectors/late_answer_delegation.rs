//! Delegation around a card that is answered later.
use super::card_answers::{CARD_ONLY, reads_back};
use super::carryover_memory::{close, in_order, plan};
use super::late_answers::{
    answer_later, asking, begin, column, next_turn, one_card, pending, reads_then_asks, step_asks,
};
use super::read_outside::fetch;
use super::results::{outward, request, scripted};
use super::*;
use crate::butler_step::step;
use crate::manage_chats::{
    stub::{next_call, output},
    until,
};
use butler_e2e::e2e::{cassette::ResponseRecord, gateway::turn_state};

fn acts(body: &Value) -> Option<ResponseRecord> {
    scripted(body, &outward())
}

fn delegates(body: &Value) -> Option<ResponseRecord> {
    let spec = if body.to_string().contains("role: steward") {
        let work = output(body, "plan").unwrap_or_default()["output"]["work"]["work_id"].clone();
        let steps = [fetch(), asking("ask"), close(&work)];
        in_order(plan("direct").into_iter().chain(steps))
    } else if request(body).contains("DELEGATE-ASK") {
        json!({"id":"hand","name":"delegate_to_steward",
            "arguments":{"request":"Ask about it","checks":["Asked"],"safe_title":"Report"}})
    } else {
        Value::Null
    };
    Some(next_call(body, &spec).map_or_else(stub::answer, |call| stub::response(&call)))
}

#[tokio::test]
async fn late_answer_to_delegated_work_keeps_the_read_mark() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut failed = Vec::new();
    for act in [false, true] {
        let s = begin(&format!("late-delegated-{act}")).await?;
        s.provider()?.set_chat_responder(delegates);
        let parent = step(&s, "general", "DELEGATE-ASK", false).await?;
        assert!(turn_state(&parent) != "failed", "setup: {parent}");
        let question = pending(&s, "TITLE-7").await?;
        crate::ask_user_support::reply(&s, &question, json!({"status":"deferred"})).await?;
        let result = "SELECT turn_id FROM btcc_turns WHERE semantic_state='delivered' AND json_extract(context_json,'$.subsessionResult') IS NOT NULL";
        until(async || {
            Ok(column(&s, "agent-runtime/btcc.sqlite", result).map_err(|error| error.to_string()))
        })
        .await?;
        let asked = "SELECT CAST(COALESCE(json_extract(t.context_json,'$.readOutside'),0) AS TEXT) FROM btcc_guided_tool_calls c JOIN btcc_turns t ON t.turn_id=c.turn_id JOIN btcc_session_relations r ON r.child_session_id=t.session_id WHERE c.tool_name='ask_user'";
        assert_eq!(
            column(&s, "agent-runtime/btcc.sqlite", asked)?,
            "1",
            "setup"
        );
        if act {
            let turn = answer_later(&s, &question, acts).await?;
            one_card(&s, &turn, &mut failed).await?;
        } else {
            let turn = answer_later(&s, &question, reads_back).await?;
            assert_eq!(turn_state(&turn), "delivered", "setup: {turn}");
            next_turn(&s, &mut failed).await?;
        }
        s.finish().await?;
    }
    assert!(failed.is_empty(), "{failed:#?}");
    Ok(())
}

/// The answer turn hands work on in words of its own.
fn hands_on(body: &Value) -> Option<ResponseRecord> {
    if body.to_string().contains("role: steward")
        || !request(body).contains("Answers to your deferred questions:")
    {
        return Some(stub::answer());
    }
    let spec = json!({"id":"hand","name":"delegate_to_steward",
        "arguments":{"request":"Set it up","checks":["Done"],"safe_title":"Report"}});
    scripted(body, &spec)
}

#[tokio::test]
async fn work_handed_on_from_a_late_answer_gets_no_card_text() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = begin("late-handed-on").await?;
    let (_, question) = step_asks(&s, "READ-THEN-ASK", reads_then_asks).await?;
    let turn = answer_later(&s, &question, hands_on).await?;
    assert_ne!(turn_state(&turn), "failed", "setup: {turn}");
    let first = until(async || {
        let requests = s.provider()?.requests();
        let first = requests
            .iter()
            .map(Value::to_string)
            .find(|r| r.contains("role: steward"));
        Ok(first.ok_or_else(|| "no delegated request".to_owned()))
    })
    .await?;
    let held: Vec<_> = CARD_ONLY
        .iter()
        .filter(|shown| first.contains(**shown))
        .collect();
    assert!(held.is_empty(), "delegated request holds {held:?}: {first}");
    s.finish().await
}
