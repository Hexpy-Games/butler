//! Terminal Steward follow-ups continue through the real gateway in one Turn.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
#[path = "delegate_followup/failure.rs"]
mod failure;
#[path = "delegate_followup/project.rs"]
pub(crate) mod project;
#[path = "delegate_followup/ordering.rs"]
mod requires_e2e_fixtures;
#[path = "delegate_followup/stub.rs"]
pub(crate) mod stub;
#[path = "delegate_followup/terminal.rs"]
pub(crate) mod terminal;
#[path = "delegate_followup/worker.rs"]
mod worker;
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    gateway::immediate_turn_id,
    scenario::{Scenario, Setup, turn_timeout},
};
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

#[tokio::test]
async fn completed_delegation_followup_starts_with_prior_results() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    followup(false, false).await
}
#[tokio::test]
async fn stopped_delegation_followup_starts_with_prior_context() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    followup(true, false).await
}
async fn followup(stopped: bool, failed: bool) -> Result<(), HarnessError> {
    let (url, script, server) = stub::start(stopped).await?;
    script
        .fault_before_close
        .store(failed, std::sync::atomic::Ordering::SeqCst);
    script
        .immediate_followup
        .store(failed, std::sync::atomic::Ordering::SeqCst);
    let s = Setup::new(if stopped {
        "FOLLOWUP-STOPPED"
    } else {
        "FOLLOWUP-COMPLETE"
    })?
    .stub_cassette(Cassette::load("TOOL-01")?)
    .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
    .start()
    .await?;
    let (owner, _) = s.turn("general", stub::OWNER).await?;
    let first = if stopped {
        tokio::time::timeout(Duration::from_secs(20), script.held.notified())
            .await
            .unwrap();
        let first = children(&s).await?.remove(0);
        let relation = first["relation"]["relation_id"].as_str().unwrap();
        let cancel =
            s.gw.post(
                &format!("/steward-relations/{relation}/cancel"),
                json!({"parent_session_id":"general"}),
            )
            .await?;
        assert_eq!(cancel.status, 202, "{cancel:?}");
        script.release.notify_one();
        wait_result(&s, relation, "cancelled").await?
    } else if failed {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(child) = children(&s).await?.first() {
                let relation = child["relation"]["relation_id"].as_str().unwrap();
                break wait_result(&s, relation, "failed").await?;
            }
            assert!(Instant::now() < deadline);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    } else {
        wait_first(&s).await?
    };
    assert_owner_answered(&s, &owner).await;
    terminal::assert_closed(
        &rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?,
        first["session_id"].as_str().unwrap(),
    );
    script
        .fault_before_close
        .store(false, std::sync::atomic::Ordering::SeqCst);
    let relation = first["relation"]["relation_id"]
        .as_str()
        .unwrap()
        .to_owned();
    *script.relation.lock().unwrap() = relation.clone();
    let before = script.requests.lock().unwrap().len();
    let started = Instant::now();
    let turn = followup_turn(&s).await?;
    assert_eq!(turn["state"], "delivered", "{turn}\n{}", s.agent.logs());
    let second = wait_second(&s, &relation).await?;
    assert_ne!(second["session_id"], first["session_id"]);
    assert_eq!(second["result"]["status"], "success");
    assert_followup(&s, &script, before, &relation, stopped, failed, &turn);
    terminal::assert_closed(
        &rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?,
        second["session_id"].as_str().unwrap(),
    );
    assert_ne!(
        second["relation"]["anchor_message_id"],
        first["relation"]["anchor_message_id"]
    );
    assert_eq!(second["relation"]["parent_turn_id"], turn["id"]);
    assert_reply(&s, &turn).await?;
    super::steward_presentation::intent::assert_child_packets_stated_once(
        &script.requests.lock().unwrap(),
    );
    eprintln!(
        "stopped={stopped}: new delegation and result in {} ms",
        started.elapsed().as_millis()
    );
    s.finish().await?;
    server.abort();
    Ok(())
}
async fn children(s: &Scenario) -> Result<Vec<Value>, HarnessError> {
    Ok(
        s.gw.get("/session-view?session_id=general").await?.data()["steward_children"]
            .as_array()
            .unwrap()
            .clone(),
    )
}
async fn followup_turn(s: &Scenario) -> Result<Value, HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(turn_timeout());
    let accepted = s.gw.say("general", stub::FOLLOWUP).await?;
    let turn_id = match immediate_turn_id(&accepted) {
        Some(id) => id,
        None => {
            assert_eq!(accepted["queued"]["text"], stub::FOLLOWUP, "{accepted}");
            assert!(accepted["queued"]["id"].as_str().is_some(), "{accepted}");
            loop {
                let messages = s.gw.messages("general").await?;
                let submitted: Vec<_> = messages
                    .iter()
                    .filter(|message| {
                        message["role"] == "user" && message["text"] == stub::FOLLOWUP
                    })
                    .collect();
                assert!(submitted.len() <= 1, "follow-up duplicated: {submitted:?}");
                if let Some(id) = submitted
                    .first()
                    .and_then(|message| message["turn_id"].as_str())
                {
                    break id.to_owned();
                }
                assert!(
                    Instant::now() < deadline,
                    "queued follow-up was not admitted: {accepted}\n{}",
                    s.agent.logs()
                );
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
    };
    s.gw.wait_terminal(
        "general",
        &turn_id,
        deadline.saturating_duration_since(Instant::now()),
    )
    .await
}
pub(crate) async fn wait_first(s: &Scenario) -> Result<Value, HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(child) = children(s).await?.first()
            && let Some(relation) = child["relation"]["relation_id"].as_str()
        {
            return wait_result(s, relation, "success").await;
        }
        assert!(Instant::now() < deadline, "{}", s.agent.logs());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
async fn wait_result(s: &Scenario, relation: &str, status: &str) -> Result<Value, HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let children = children(s).await?;
        let child = children
            .iter()
            .find(|c| c["relation"]["relation_id"] == relation)
            .unwrap();
        let messages = s.gw.messages("general").await?;
        if child["terminal"] == true
            && child["result"]["status"] == status
            && messages
                .iter()
                .any(|m| m["text"] == "원문 확인 결과를 정리했습니다.")
        {
            return Ok(child.clone());
        }
        assert!(
            Instant::now() < deadline,
            "{children:?}\n{}",
            s.agent.logs()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
async fn assert_owner_answered(s: &Scenario, owner: &str) {
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite")).unwrap();
    let conversation =
        rusqlite::Connection::open(s.sandbox.data.join("runtime/conversation-store.sqlite"))
            .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let btcc = db.query_row(
            "SELECT semantic_state, final_disposition, suspension_reason, canonical_assistant_message_id
             FROM btcc_turns WHERE turn_id=?1",
            [owner],
            |row| Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
            )),
        ).optional().unwrap();
        let status: Option<String> = conversation
            .query_row(
                "SELECT status FROM conversation_turns WHERE id=?1",
                [owner],
                |row| row.get(0),
            )
            .optional()
            .unwrap();
        let outcome = conversation.query_row(
            "SELECT q.origin_kind, a.origin_kind, a.turn_id,
                    (SELECT json_extract(p.content_json,'$.text') FROM conversation_parts p WHERE p.message_id=a.id AND p.kind='text'),
                    (SELECT r.origin_kind FROM conversation_turn_outcomes ro JOIN conversation_messages r ON r.id=ro.request_message_id WHERE ro.turn_id=a.turn_id),
                    a.id
             FROM conversation_turn_outcomes o
             JOIN conversation_messages q ON q.id=o.request_message_id
             JOIN conversation_messages a ON a.id=o.public_assistant_message_id
             WHERE o.turn_id=?1",
            [owner],
            |row| Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, String>(5)?,
            )),
        ).optional().unwrap();
        let count = outcome.as_ref().map(|(_, _, _, _, _, reply_id)| {
            conversation.query_row(
                "SELECT count(*) FROM conversation_turn_outcomes o JOIN conversation_messages q ON q.id=o.request_message_id
                 WHERE o.public_assistant_message_id=?1 AND q.origin_kind='user_input'",
                [reply_id],
                |row| row.get::<_, i64>(0),
            ).unwrap()
        });
        if matches!(&btcc, Some((state, Some(disposition), None, Some(_)))
            if state == "delivered" && disposition == "completed")
            && status.as_deref() == Some("complete")
            && matches!(&outcome, Some((request, answer, Some(turn), Some(text), Some(origin), _))
                if request == "user_input" && answer == "assistant_public" && turn != owner
                    && text.contains("원문 확인 결과를 정리했습니다.") && origin == "internal_control")
            && count == Some(1)
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "owner={owner}, BTCC={btcc:?}, status={status:?}, outcome={outcome:?}, memory count={count:?}\n{}",
            s.agent.logs()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
async fn wait_second(s: &Scenario, prior: &str) -> Result<Value, HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let children = children(s).await?;
        if children.len() == 2 {
            let second = children
                .iter()
                .find(|c| c["relation"]["relation_id"] != prior)
                .unwrap();
            if second["terminal"] == true && second["result"]["status"] == "success" {
                return Ok(second.clone());
            }
        }
        assert!(
            Instant::now() < deadline,
            "{children:?}\n{}",
            s.agent.logs()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
fn assert_followup(
    s: &Scenario,
    script: &stub::Script,
    before: usize,
    relation: &str,
    stopped: bool,
    failed: bool,
    turn: &Value,
) {
    let requests = script.requests.lock().unwrap();
    let followups: Vec<_> = requests[before..]
        .iter()
        .filter(|body| {
            butler_e2e::e2e::matching::key("/v1/responses", body, &Default::default()).user_request
                == stub::FOLLOWUP
        })
        .collect();
    assert_eq!(followups.len(), 2, "{followups:?}");
    assert!(
        followups[0]
            .to_string()
            .contains("closed: new requests use delegate_to_steward(previous_relation_id)")
    );
    assert!(followups[0].to_string().contains("previous_relation_id"));
    let feedback = followups[1]["input"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i["output"].as_str())
        .filter_map(|o| serde_json::from_str::<Value>(o).ok())
        .find(|o| o.pointer("/output/error/code") == Some(&json!("delegated_session_closed")))
        .unwrap();
    assert_eq!(
        feedback["output"]["next_action"]["previous_relation_id"],
        relation
    );
    assert!(feedback["output"]["next_action"].get("requires").is_none());
    assert_eq!(
        feedback["output"]["prior_context"]["result"]["status"],
        if stopped {
            "cancelled"
        } else if failed {
            "failed"
        } else {
            "success"
        }
    );
    let child_request = format!(
        "role: steward user_request (the user's own words, verbatim): {} request (Butler's reading): {}",
        stub::FOLLOWUP,
        stub::FOLLOWUP
    );
    let child = requests[before..]
        .iter()
        .find(|body| {
            butler_e2e::e2e::matching::key("/v1/responses", body, &Default::default())
                .user_request
                .starts_with(&child_request)
        })
        .unwrap()
        .to_string();
    assert!(child.contains(stub::OWNER));
    assert!(child.contains(relation));
    if !stopped && !failed {
        assert!(child.contains("Original evidence: paper A verified."));
    }
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite")).unwrap();
    let count: i64 = db.query_row("SELECT count(*) FROM btcc_subsession_delegations d JOIN btcc_session_relations r USING(relation_id) WHERE r.parent_turn_id=?1", [turn["id"].as_str().unwrap()], |row| row.get(0)).unwrap();
    assert_eq!(
        count, 1,
        "fresh delegation must start in the follow-up Turn"
    );
    let packet: String = db.query_row("SELECT packet_json FROM btcc_subsession_delegations d JOIN btcc_session_relations r USING(relation_id) WHERE r.parent_turn_id=?1", [turn["id"].as_str().unwrap()], |row| row.get(0)).unwrap();
    let packet: Value = serde_json::from_str(&packet).unwrap();
    assert!(packet["prior_context"].as_str().unwrap().contains(relation));
    assert_eq!(
        packet["objective"],
        "다시 조사해줄래? 추가 원문도 확인해 주세요."
    );
    let roots: Vec<(String, String)> = {
        let mut q = db.prepare("SELECT d.root_work_id,w.status FROM btcc_subsession_delegations d JOIN btcc_guided_works w ON w.work_id=d.root_work_id ORDER BY d.created_at").unwrap();
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(roots.len(), 2);
    assert_ne!(roots[0].0, roots[1].0);
    assert_eq!(
        roots[0].1,
        if stopped || failed {
            "abandoned"
        } else {
            "completed"
        }
    );
    assert_eq!(roots[1].1, "completed");
}
async fn assert_reply(s: &Scenario, turn: &Value) -> Result<(), HarnessError> {
    let messages = s.gw.messages("general").await?;
    let reply = messages
        .iter()
        .filter(|m| m["turn_id"] == turn["id"] && m["role"] == "assistant")
        .filter_map(|m| m["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(reply.contains("다시 조사하겠습니다"), "{reply}");
    for forbidden in ["새로 시작해", "연결이 종료", "미안", "restart"] {
        assert!(!reply.contains(forbidden), "{reply}");
    }
    Ok(())
}
