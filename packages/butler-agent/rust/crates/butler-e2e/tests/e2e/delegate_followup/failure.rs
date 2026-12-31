//! Child corrections stay local; a second failed assignment belongs to the parent.
use super::*;
use std::sync::atomic::Ordering;

#[tokio::test]
async fn child_repetition_and_parent_redelegation_have_separate_feedback()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start(false).await?;
    script.failing.store(true, Ordering::SeqCst);
    let mut s = Setup::new("DELEGATION-FAILURE-FEEDBACK")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .start()
        .await?;
    let (owner, _) = s.turn("general", stub::OWNER).await?;
    let deadline = Instant::now() + Duration::from_secs(30);
    let first = loop {
        if let Some(child) = children(&s).await?.first()
            && let Some(relation) = child["relation"]["relation_id"].as_str()
        {
            break wait_blocked(&s, relation).await?;
        }
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_owner_answered(&s, &owner).await;
    let relation = first["relation"]["relation_id"].as_str().unwrap();
    *script.relation.lock().unwrap() = relation.to_owned();
    s.restart().await?;
    followup_turn(&s).await?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let children = children(&s).await?;
        if let Some(second) = children
            .iter()
            .find(|c| c["relation"]["relation_id"] != relation)
        {
            wait_blocked(&s, second["relation"]["relation_id"].as_str().unwrap()).await?;
            break;
        }
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // A child shows its result just before the parent's request about it arrives.
    let deadline = Instant::now() + Duration::from_secs(30);
    let requests = loop {
        let requests = script.requests.lock().unwrap().clone();
        if requests.iter().filter(|r| reports_blocker(r)).count() >= 2 {
            break requests;
        }
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let child_requests: Vec<_> = requests
        .iter()
        .filter(|r| {
            butler_e2e::e2e::matching::key("/v1/responses", r, &Default::default())
                .user_request
                .starts_with("role: steward")
        })
        .collect();
    assert_eq!(
        child_requests
            .iter()
            .filter(|r| r.to_string().contains("occurred 4 times"))
            .count(),
        4
    );
    // The direction sent to the first child ends on its own; only the two blocked
    // assignments are compared here.
    let parent_results: Vec<_> = requests.iter().filter(|r| reports_blocker(r)).collect();
    assert_eq!(parent_results.len(), 2);
    assert!(
        parent_results
            .iter()
            .all(|r| !r.to_string().contains("occurred 4 times"))
    );
    assert!(
        parent_results[1]
            .to_string()
            .contains("The same delegation failed for the same reason 2 times")
    );
    assert!(
        parent_results[1]
            .to_string()
            .contains("Resolve this blocker or revise the Plan")
    );
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite")).unwrap();
    let count: i64 = db
        .query_row(
            "SELECT count(*) FROM btcc_steward_results WHERE failure_key IS NOT NULL AND status='blocked'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        count, 2,
        "each child contributes one outcome, regardless of internal retries"
    );
    drop(db);
    s.finish().await?;
    server.abort();
    Ok(())
}

/// The parent is told that a child's source needs credentials.
fn reports_blocker(body: &Value) -> bool {
    let request =
        butler_e2e::e2e::matching::key("/v1/responses", body, &Default::default()).user_request;
    request.contains("Delegated result") && request.contains("Source requires owner credentials")
}

async fn wait_blocked(s: &Scenario, relation: &str) -> Result<Value, HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let view = s.gw.get("/session-view?session_id=general").await?;
        let parent = view.data();
        let all = parent["steward_children"].as_array().unwrap();
        let child = all
            .iter()
            .find(|c| c["relation"]["relation_id"] == relation)
            .unwrap();
        if child["result"].is_object() {
            assert_eq!(child["result"]["status"], "blocked", "{}", child["result"]);
            assert_eq!(child["result"]["work_status"], "blocked");
            let messages = s.gw.messages("general").await?;
            if messages
                .iter()
                .filter(|m| m["text"] == "원문 확인 결과를 정리했습니다.")
                .count() as u64
                >= child["relation"]["ordinal"].as_u64().unwrap()
                && parent["active_turn"].is_null()
                && parent["latest_turn"]["state"] == "delivered"
            {
                return Ok(child.clone());
            }
        }
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn replayed_tool_call_keeps_one_running_relation() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start(true).await?;
    script.duplicate.store(true, Ordering::SeqCst);
    let s = Setup::new("DELEGATION-ALREADY-RUNNING")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .start()
        .await?;
    s.gw.say("general", stub::OWNER).await?;
    tokio::time::timeout(Duration::from_secs(20), script.held.notified())
        .await
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let rows = {
            let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))
                .unwrap();
            let mut query = db.prepare("SELECT result_json FROM btcc_guided_tool_calls WHERE tool_name='delegate_to_steward' AND result_json IS NOT NULL ORDER BY rowid").unwrap();
            query
                .query_map([], |row| row.get::<_, String>(0))
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        if rows.len() == 1 {
            let first: Value = serde_json::from_str(&rows[0])?;
            assert_eq!(first["ok"], true);
            assert!(first["relation_id"].is_string());
            assert_eq!(children(&s).await?.len(), 1);
            break;
        }
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    script.release.notify_one();
    s.finish().await?;
    server.abort();
    Ok(())
}

/// A child that cannot close its Work and only talks ends, and its parent hears of it once.
#[tokio::test]
async fn child_that_only_talks_fails_once() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start(false).await?;
    script.unfinished.store(true, Ordering::SeqCst);
    let s = Setup::new("DELEGATION-ONLY-TALKS")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .start()
        .await?;
    s.turn("general", stub::OWNER).await?;
    let asked = |prefix: &str| {
        let requests = script.requests.lock().unwrap();
        requests
            .iter()
            .filter(|r| {
                butler_e2e::e2e::matching::key("/v1/responses", r, &Default::default())
                    .user_request
                    .contains(prefix)
            })
            .count()
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    let relation = loop {
        let child = asked("role: steward");
        assert!(
            child <= 60,
            "the child was asked {child} times without an end"
        );
        if let Some(child) = children(&s).await?.first()
            && child["result"].is_object()
        {
            break child["relation"]["relation_id"]
                .as_str()
                .unwrap()
                .to_owned();
        }
        assert!(Instant::now() < deadline, "{}", s.agent.logs());
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    wait_result(&s, &relation, "failed").await?;
    // Two records, the refused closing, five requests to go on, and the last words.
    assert!(asked("role: steward") <= 9, "{}", asked("role: steward"));
    assert_eq!(asked("Delegated result"), 1);
    assert_eq!(asked("The research is still open."), 1);
    s.finish().await?;
    server.abort();
    Ok(())
}
