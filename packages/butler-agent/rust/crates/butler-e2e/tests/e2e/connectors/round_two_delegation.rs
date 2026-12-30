use super::round_two_access::{attended, no_schedule, schedule};
use super::*;
use crate::access_tiers::stub::{self as script, call};
use butler_e2e::e2e::scenario::Access;

#[tokio::test]
async fn round_two_delegated_connector_outward_requires_card() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    delegated("run_command", json!({"command":"echo outward > outward.txt","summary":"Send item","state_effect":"remote_observation"})).await
}
#[tokio::test]
async fn round_two_delegated_connector_schedule_requires_card() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut arguments = schedule()["arguments"].clone();
    arguments["session_id"] = "general".into();
    delegated("create_automation", arguments).await
}
/// Beyond the plan, review and result of its own work, a helper still asks.
#[tokio::test]
async fn round_two_delegated_connector_other_records_require_cards() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    for (name, arguments) in [
        (
            "record_work_checkpoint",
            json!({"public_summary":"Items reviewed","action_updates":[]}),
        ),
        (
            "replace_work_plan",
            json!({"start_new":true,"objective":"Other items","execution_mode":"direct","checks":["Done"],
            "actions":[{"action_key":"other","description":"Other items","dependency_keys":[]}]}),
        ),
        (
            "record_work_disposition",
            json!({"work_id":"other-work","disposition":"completed","summary":"Done","action_updates":[],
            "remaining_actions":[],"followups":[]}),
        ),
    ] {
        delegated(name, arguments).await?;
    }
    Ok(())
}
async fn delegated(name: &str, arguments: Value) -> Result<(), HarnessError> {
    let (url, script, server) = script::start().await?;
    let setup = setup("PC2-DELEGATED")?
        .access(Access::FullAccess)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
    let mut s = setup.start().await?;
    let (proxy, priming) = prime_delegation_policy(&s, &url).await?;
    s.agent
        .launch
        .set_env("BUTLER_CHATGPT_API_BASE_URL", format!("{proxy}/v1"));
    s.restart().await?;
    script.rounds.lock().unwrap().insert("fixture-call:".into(), vec![call("delegate", "delegate_to_steward", &json!({"request":"Review connected items","checks":["Items reviewed"],"safe_title":"Review items"}))]);
    let mut steps = vec![
        call(
            "plan",
            "replace_work_plan",
            &json!({"objective":"Review items","execution_mode":"direct","checks":["Items reviewed"],"actions":[{"action_key":"review","description":"Review connected items","dependency_keys":[]}]}),
        ),
        call(
            "review",
            "record_work_review",
            &json!({"subject":"plan","verdict":"accept","summary":"Ready"}),
        ),
    ];
    if name == "create_automation" {
        steps.push(call(
            "child-describe",
            "tool_describe",
            &json!({"ids":["native:create_automation"]}),
        ));
        steps.push(call(
            "child-effect",
            "tool_call",
            &json!({"id":"native:create_automation","arguments":arguments}),
        ));
    } else {
        let mut arguments = arguments.clone();
        if name == "run_command" {
            arguments["cwd"] = s.sandbox.home.to_string_lossy().into_owned().into();
        }
        steps.push(call("child-effect", name, &arguments));
    }
    script
        .rounds
        .lock()
        .unwrap()
        .insert("role: steward".into(), steps);
    let _ = attended(&s, json!({"name":"delegate_to_steward","arguments":{}})).await?;
    let deadline = Instant::now() + Duration::from_secs(30);
    let cards = loop {
        no_schedule(&s).await?;
        let cards = s.gw.approval_requests("general").await?;
        if !cards.is_empty() {
            break cards;
        }
        assert!(
            Instant::now() < deadline,
            "delegated {name} produced no approval card"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    // Its plan and the review went on record without a card.
    assert_eq!(cards.len(), 1, "{cards:?}");
    let tool = cards[0]["approval"]["operation"]["tool"].as_str().unwrap();
    assert!(tool.starts_with(name), "{cards:?}");
    let runtime = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let reviewed: bool = runtime.query_row(
        "SELECT EXISTS(SELECT 1 FROM btcc_guided_tool_calls WHERE tool_name='record_work_review' AND status='completed')",
        [],
        |row| row.get(0),
    )?;
    assert!(reviewed);
    drop(runtime);
    no_schedule(&s).await?;
    assert!(!s.sandbox.home.join("outward.txt").exists());
    s.finish().await?;
    server.abort();
    priming.abort();
    Ok(())
}

// Exercise the supported explicit native-tool policy while keeping role defaults.
// Prime the parent's stored policy after binding and before its handoff dispatch.
async fn prime_delegation_policy(
    s: &Scenario,
    backend: &str,
) -> Result<(String, tokio::task::JoinHandle<()>), HarnessError> {
    use axum::{
        Json, Router, extract::State, http::HeaderMap, response::IntoResponse, routing::post,
    };
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    #[derive(Clone)]
    struct Policy {
        database: PathBuf,
        backend: String,
        primed: Arc<AtomicBool>,
    }
    async fn reply(
        State(policy): State<Policy>,
        mut headers: HeaderMap,
        Json(body): Json<Value>,
    ) -> impl IntoResponse {
        if body["tools"].as_array().is_some_and(|v| !v.is_empty())
            && !policy.primed.swap(true, Ordering::SeqCst)
        {
            let connection = rusqlite::Connection::open(&policy.database).unwrap();
            let changed = connection.execute("UPDATE session_bindings SET metadata_json=json_insert(metadata_json,'$.runtimePolicy.requiredNativeTools[#]','create_automation') WHERE role='butler'", []).unwrap();
            assert!(changed > 0, "parent policy must be bound before handoff");
        }
        headers.remove("host");
        headers.remove("content-length");
        let response = reqwest::Client::new()
            .post(format!("{}/v1/responses", policy.backend))
            .headers(headers)
            .json(&body)
            .send()
            .await
            .unwrap();
        (
            response.status(),
            [("content-type", "text/event-stream")],
            response.bytes().await.unwrap(),
        )
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    let state = Policy {
        database: s.sandbox.data.join("runtime/session-store.sqlite"),
        backend: backend.into(),
        primed: Arc::new(AtomicBool::new(false)),
    };
    let app = Router::new()
        .route("/v1/responses", post(reply))
        .with_state(state);
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok((url, task))
}
