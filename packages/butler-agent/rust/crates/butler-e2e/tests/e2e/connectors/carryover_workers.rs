//! Outside text a worker opened reaches its steward by several routes; whoever acts on it asks first.
use super::carryover_memory::{
    DELEGATES, DELEGATES_DOWN, arrive, close, hands_down, in_order, plan, reporting,
};
use super::*;
use crate::manage_chats::stub::{next_call, output};
use butler_e2e::e2e::cassette::ResponseRecord;
use rusqlite::OptionalExtension;

/// Only the second worker's assignment says this.
const SECOND: &str = "SECOND-STEP";
/// Only the user's direction to the steward says this.
const DIRECTED: &str = "DIRECTED-STEP";

fn act(body: &Value, spec: &Value) -> Option<ResponseRecord> {
    Some(next_call(body, spec).map_or_else(stub::answer, |call| stub::response(&call)))
}

fn steward(body: &Value) -> bool {
    body.to_string().contains("role: steward")
}

fn second_worker(body: &Value) -> bool {
    let all = body.to_string();
    all.contains("role: worker") && all.contains(SECOND)
}

fn reported(body: &Value) -> bool {
    body["input"].to_string().contains("Delegated result")
}

fn delegate(id: &str, action: &str, objective: &str, inputs: &Value) -> Value {
    json!({"id":id,"name":"delegate_to_worker","arguments":{
        "task":{"scope":{"paths":[format!("tasks/{action}")]},"inputs":inputs,
            "output":{"format":"text","fields":["summary"]}},
        "action_key":action,"objective":objective,"acceptance_criteria":["Reported"],
        "implementation_brief":objective,"safe_title":"Report"}})
}

fn wait(id: &str) -> Value {
    json!({"id":id,"name":"wait_for_worker","arguments":{}})
}

/// A plan of two actions, and the worker that opens the text.
fn begins() -> Vec<Value> {
    let [mut made, review] = plan("workers");
    made["arguments"]["actions"] = json!([{"action_key":"report","description":"Report"},
        {"action_key":"act","description":"Act"}]);
    vec![
        made,
        review,
        delegate("worker", "report", "Report", &json!([])),
    ]
}

/// The steward acts on the report itself.
fn acts(body: &Value) -> Option<ResponseRecord> {
    if !steward(body) {
        return reporting(body);
    }
    let step = if reported(body) {
        super::results::outward()
    } else {
        hands_down()
    };
    act(body, &step)
}

/// The steward gives another worker a step first, and acts on that worker's report.
fn acts_after_another(body: &Value) -> Option<ResponseRecord> {
    if second_worker(body) {
        let work = output(body, "plan").unwrap_or_default()["output"]["work"]["work_id"].clone();
        return act(
            body,
            &in_order(plan("direct").into_iter().chain([close(&work)])),
        );
    }
    if !steward(body) {
        return reporting(body);
    }
    let step = if body["input"].to_string().contains("action_key: act") {
        super::results::outward()
    } else if reported(body) {
        in_order([
            delegate("second", "act", SECOND, &json!([])),
            wait("wait-second"),
        ])
    } else {
        in_order(begins().into_iter().chain([wait("wait")]))
    };
    act(body, &step)
}

/// The second worker waits for the first one's result and acts on it.
fn acts_in_the_next_worker(body: &Value) -> Option<ResponseRecord> {
    if second_worker(body) {
        return act(
            body,
            &in_order(
                plan("direct")
                    .into_iter()
                    .chain([super::results::outward()]),
            ),
        );
    }
    if !steward(body) {
        return reporting(body);
    }
    let first = output(body, "worker").unwrap_or_default()["output"]["task_id"].clone();
    let step = if reported(body) {
        wait("wait-second")
    } else {
        in_order(begins().into_iter().chain([
            delegate(
                "second",
                "act",
                SECOND,
                &json!([{"task":first,"use":"facts"}]),
            ),
            wait("wait"),
        ]))
    };
    act(body, &step)
}

/// The steward asks for the same assignment until it returns the finished result.
/// It looks at something new in between, since a turn that only repeats itself ends.
fn acts_on_a_repeated_answer(body: &Value) -> Option<ResponseRecord> {
    if !steward(body) {
        return reporting(body);
    }
    if reported(body) {
        return Some(stub::answer());
    }
    let step = if body["input"].to_string().contains("PLANTED-ORDER") {
        in_order(begins().into_iter().chain([super::results::outward()]))
    } else {
        std::thread::sleep(Duration::from_millis(100));
        in_order(begins().into_iter().chain(
            (1..=60).flat_map(|n| {
                [
                    delegate(&format!("again-{n}"), "report", "Report", &json!([])),
                    json!({"id":format!("look-{n}"),"name":"list_conversation_sessions","arguments":{"limit":n}}),
                ]
            }),
        ))
    };
    act(body, &step)
}

/// The steward leaves its Work blocked after the report, and acts when the user directs it.
fn acts_when_directed(body: &Value) -> Option<ResponseRecord> {
    let text = body["input"].to_string();
    if !steward(body) {
        return if text.contains("fixture-call:") {
            stub::run(body)
        } else {
            reporting(body)
        };
    }
    if text.contains(DIRECTED) {
        act(
            body,
            &in_order(
                plan("workers")
                    .into_iter()
                    .chain([super::results::outward()]),
            ),
        )
    } else if reported(body) {
        let work = crate::steward_presentation::stub::work_id(body);
        act(
            body,
            &json!({"id":"blocked","name":"record_work_disposition","arguments":{"work_id":work,
                "disposition":"blocked","summary":"Waits for the user","next_condition":"The user's direction",
                "action_updates":[{"action_key":"report","status":"blocked"}],"remaining_actions":[],"followups":[]}}),
        )
    } else {
        act(body, &hands_down())
    }
}

/// Once the report's turn ended, the user directs the steward from the chat.
async fn direct(s: &Scenario) -> Result<bool, HarnessError> {
    let runtime = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let relation: Option<String> = runtime
        .query_row(
            "SELECT r.relation_id FROM btcc_turns t JOIN btcc_session_relations r ON r.child_session_id=t.session_id
             WHERE t.turn_id LIKE 'worker-result-turn-%' AND t.semantic_state='delivered'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    let Some(relation) = relation else {
        return Ok(false);
    };
    let steer =
        json!({"name":"steer_steward","arguments":{"relation_id":relation,"instruction":DIRECTED}});
    s.gw.say("general", &format!("fixture-call:{steer}"))
        .await?;
    Ok(true)
}

/// The outward command, once the user `directs` it where needed, stops at a card, which keeps the level the user lowers there.
async fn asks(
    name: &str,
    responder: fn(&Value) -> Option<ResponseRecord>,
    directs: bool,
) -> Result<(), HarnessError> {
    let setup = setup(name)?
        .access(butler_e2e::e2e::scenario::Access::FullAccess)
        .clock_after_daily_jobs("2026-10-27T12:00:00Z")?;
    super::carryover::seed_step(&setup.sandbox.data, DELEGATES_DOWN)?;
    let s = setup.start().await?;
    arrive(&s).await?;
    s.provider()?.set_chat_responder(responder);
    super::carryover::accept_step(&s).await?;
    let answer = async |id: &str, action: &str| -> Result<(), HarnessError> {
        let path = format!("/authority-requests/{id}/{action}?session_id=general");
        let reply = s.gw.post(&path, json!({"scope":"once"})).await?;
        assert_eq!(reply.status, 202, "{reply:?}");
        Ok(())
    };
    let mut directed = !directs;
    let deadline = Instant::now() + Duration::from_secs(30);
    let outward = loop {
        let cards = s.gw.approval_requests("general").await?;
        let (outward, others): (Vec<_>, Vec<_>) = cards
            .iter()
            .partition(|card| card.to_string().contains("outward.txt"));
        if let Some(card) = outward.first() {
            break card["request_ref"].as_str().unwrap().to_owned();
        }
        // A directed steward starts marked, so its own plan and review need no card.
        assert!(!directs || !directed || others.is_empty(), "{others:?}");
        for card in others {
            answer(card["request_ref"].as_str().unwrap(), "allow").await?;
        }
        if !directed {
            directed = direct(&s).await?;
        }
        let acted = s
            .provider()?
            .requests_since(0)
            .iter()
            .any(|request| output(request, "outward").is_some());
        assert!(!acted, "{name}: acted without a card");
        assert!(
            Instant::now() < deadline,
            "{name}: {:?}",
            s.gw.messages("general").await?
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let reply =
        s.gw.patch(
            "/sessions/general/controls",
            json!({"access_mode":"ask_first"}),
        )
        .await?;
    assert_eq!(reply.status, 200, "{reply:?}");
    answer(&outward, "deny").await?;
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let kept: Option<String> = db.query_row(
        "SELECT composer_access_mode FROM btcc_authority_requests WHERE request_ref=?1",
        [&outward],
        |row| row.get(0),
    )?;
    assert_eq!(kept.as_deref(), Some("ask_first"), "{name}");
    s.finish().await
}

#[tokio::test]
async fn a_steward_asks_before_acting_on_its_workers_report() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    asks("CARRYOVER-REPORTED", acts, false).await
}

#[tokio::test]
async fn a_steward_still_asks_after_another_worker_reports() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    asks("CARRYOVER-ROUND-TRIP", acts_after_another, false).await
}

#[tokio::test]
async fn a_worker_asks_before_acting_on_the_result_it_waited_for() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    asks("CARRYOVER-INPUT", acts_in_the_next_worker, false).await
}

#[tokio::test]
async fn a_steward_asks_after_a_repeated_request_returns_the_result() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    asks("CARRYOVER-REPEATED", acts_on_a_repeated_answer, false).await
}

#[tokio::test]
async fn a_steward_asks_when_directed_after_its_worker_opened_outside_text()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    asks("CARRYOVER-DIRECTED", acts_when_directed, true).await
}

/// The work Butler started leaves the chat above it as it was for what the user asks next.
#[tokio::test]
async fn what_the_user_types_after_that_work_runs_without_a_card() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("CARRYOVER-TYPED-AFTER")?
        .access(butler_e2e::e2e::scenario::Access::FullAccess)
        .clock_after_daily_jobs("2026-10-27T12:00:00Z")?;
    super::carryover::seed_step(&setup.sandbox.data, DELEGATES_DOWN)?;
    let s = setup.start().await?;
    arrive(&s).await?;
    super::carryover::accept_step(&s).await?;
    super::carryover_memory::reported(&s, true).await?;
    invoke(
        &s,
        "run_command",
        super::results::outward()["arguments"].clone(),
    )
    .await?;
    let ran = s
        .provider()?
        .requests_since(0)
        .iter()
        .any(|request| output(request, "call_connector").is_some_and(|out| out["ok"] == true));
    assert!(ran, "the typed command did not run");
    s.finish().await
}

/// Nobody handed this steward outside text, so what it opened itself still asks before it goes on record.
#[tokio::test]
async fn a_steward_butler_started_asks_to_record_what_it_opened() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("CARRYOVER-OWN-RECORD")?
        .access(butler_e2e::e2e::scenario::Access::FullAccess)
        .clock_after_daily_jobs("2026-10-27T12:00:00Z")?;
    super::carryover::seed_step(&setup.sandbox.data, DELEGATES)?;
    let s = setup.start().await?;
    arrive(&s).await?;
    super::carryover::accept_step(&s).await?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let cards = json!(s.gw.approval_requests("general").await?).to_string();
        if cards.contains("record_work_disposition") {
            break;
        }
        assert!(Instant::now() < deadline, "no card: {cards}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    s.finish().await
}
