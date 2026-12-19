//! ChatGPT-plan user flows through public agent routes.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
use super::chatgpt_sign_in::{account, settle, start};
use butler_e2e::e2e::{HarnessError, fake_chatgpt::FakeChatGptAuthority};
use serde_json::json;

#[tokio::test]
async fn siwc_14_legacy_migration_preserves_credentials_until_success() -> Result<(), HarnessError>
{
    butler_e2e::gate!();
    let authority = FakeChatGptAuthority::start().await?;
    let setup = butler_e2e::e2e::scenario::Setup::new("SIWC-14")?
        .without_credential()
        .synthetic(butler_e2e::e2e::provider::Script {
            rounds: 0,
            path_for: Box::new(|_| String::new()),
            final_text: "migration-ok".into(),
        })
        .env("BUTLER_CHATGPT_AUTH_ISSUER", &authority.issuer);
    let path = setup.sandbox.data.join("auth/openai-codex.json");
    std::fs::create_dir_all(path.parent().unwrap())?;
    let original = b"{\"accessToken\":\"legacy-secret\"}";
    std::fs::write(&path, original)?;
    let s = setup.start().await?;
    let view = account(&s).await?;
    assert_eq!(view["status"], "legacy_sign_in_required");
    assert_eq!(view["legacy_prompt_pending"], true);
    assert!(!s.sandbox.data.join("auth/chatgpt-host.json").exists());
    let ack =
        s.gw.post("/setup/chatgpt-account/notice", json!({"kind":"legacy"}))
            .await?;
    assert_eq!(ack.status, 200);
    assert_eq!(account(&s).await?["legacy_prompt_pending"], false);
    let (_, turn) = s.turn("general", "continue after migration notice").await?;
    assert_eq!(butler_e2e::e2e::gateway::turn_state(&turn), "failed");
    assert!(turn.to_string().contains("chatgpt_sign_in_required"));
    assert_eq!(s.provider()?.requests(), [] as [serde_json::Value; 0]);
    assert!(authority.seen().is_empty());
    assert_eq!(std::fs::read(&path)?, original);
    let flow = start(&s, json!({})).await?;
    authority.browser(&flow).await?;
    assert_eq!(settle(&s, &flow).await?["status"], "completed");
    assert!(!path.exists());
    assert_eq!(account(&s).await?["plan_notice_pending"], true);
    let ack =
        s.gw.post("/setup/chatgpt-account/notice", json!({"kind":"plan"}))
            .await?;
    assert_eq!(ack.status, 200);
    assert_eq!(account(&s).await?["plan_notice_pending"], false);
    s.finish().await
}

#[tokio::test]
async fn cf_02_chatgpt_plan_cache_affinity() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    use axum::{Json, Router, http::HeaderMap, routing::post};
    use butler_e2e::e2e::{
        chatgpt_wire, gateway::turn_state, matching, sanitize::Placeholders, scenario::Setup,
    };
    use serde_json::Value;
    use std::{
        sync::{Arc, Mutex},
        time::Duration,
    };
    use tokio::sync::Notify;

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let base = format!("http://{}/v1", listener.local_addr()?);
    let requests = Arc::new(Mutex::new(Vec::new()));
    let worker_seen = Arc::new(Notify::new());
    let recorded = requests.clone();
    let worker_arrival = worker_seen.clone();
    let reply = move |headers: HeaderMap, Json(body): Json<Value>| {
        let recorded = recorded.clone();
        let worker_arrival = worker_arrival.clone();
        async move {
            let key = matching::key("/v1/responses", &body, &Placeholders::default());
            let worker = key.user_request.starts_with("role: worker");
            let steward = !worker
                && (key.user_request.starts_with("role: steward")
                    || body["instructions"]
                        .as_str()
                        .is_some_and(|s| s.contains("You run one delegated Work for Butler")));
            let chat = !steward
                && matches!(
                    key.user_request.as_str(),
                    "Check the evidence" | "Delegate the evidence check"
                );
            let session_id = headers
                .get("session-id")
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            let cache_key = body["prompt_cache_key"].as_str().map(str::to_owned);
            let mut requests = recorded.lock().unwrap();
            requests.push((chat, worker, session_id, cache_key));
            let id = format!("item-{}", requests.len());
            drop(requests);
            if worker {
                worker_arrival.notify_one();
            }
            let step = key
                .round
                .iter()
                .filter(|kind| kind.as_str() == "function_call_output")
                .count();
            let (name, arguments) = match (chat, steward, step) {
                (true, false, 0) if key.user_request == "Delegate the evidence check" => (
                    "delegate_to_steward",
                    json!({"request":"Verify evidence","checks":["Evidence verified"],"safe_title":"Verify evidence"}),
                ),
                (false, true, 0) => (
                    "replace_work_plan",
                    json!({"objective":"Verify evidence","execution_mode":"workers","actions":[{"action_key":"verify","description":"Verify evidence","dependency_keys":[]}],"checks":["Evidence verified"]}),
                ),
                (false, true, 1) => (
                    "record_work_review",
                    json!({"subject":"plan","verdict":"accept","summary":"Ready"}),
                ),
                (false, true, 2) => (
                    "delegate_to_worker",
                    json!({"action_key":"verify","objective":"Verify evidence","acceptance_criteria":["Evidence verified"],"implementation_brief":"Verify evidence","safe_title":"Verify evidence","task":{"scope":{"paths":["tasks/verify"]},"output":{"format":"text","fields":["summary"]}}}),
                ),
                (false, true, 3) => ("wait_for_worker", json!({})),
                _ => ("", Value::Null),
            };
            let item = if name.is_empty() {
                json!({"type":"message","id":id,"role":"assistant","status":"completed","content":[{"type":"output_text","text":"Evidence checked.","annotations":[]}]})
            } else {
                json!({"type":"function_call","id":id,"call_id":id,"name":name,"arguments":arguments.to_string(),"status":"completed"})
            };
            (
                [("content-type", "text/event-stream")],
                crate::token_cache_support::wire(&item),
            )
        }
    };
    let router = Router::new()
        .route("/v1/responses", post(reply))
        .route_layer(axum::middleware::from_fn(chatgpt_wire::validate));
    let server = tokio::spawn(async move { axum::serve(listener, router).await });
    let s = Setup::new("CF-02")?
        .env("BUTLER_CHATGPT_API_BASE_URL", base)
        .start()
        .await?;
    s.gw.patch("/sessions/general", json!({"title":"Cache affinity"}))
        .await?;
    for message in ["Check the evidence", "Delegate the evidence check"] {
        let (_, turn) = s.turn("general", message).await?;
        assert_eq!(turn_state(&turn), "delivered", "{turn}");
    }
    tokio::time::timeout(Duration::from_secs(30), worker_seen.notified())
        .await
        .expect("Delegated worker reached the stub provider");
    {
        let requests = requests.lock().unwrap();
        let chat: Vec<_> = requests.iter().filter(|request| request.0).collect();
        assert!(chat.len() >= 2);
        let (_, _, first, _) = chat[0];
        assert!(first.as_deref().is_some_and(|id| !id.is_empty()));
        for (_, _, session_id, cache_key) in chat {
            assert_eq!(session_id, first);
            assert_eq!(session_id, cache_key);
        }
        for (_, _, session_id, cache_key) in requests.iter().filter(|request| request.1) {
            assert!(session_id.as_deref().is_some_and(|id| !id.is_empty()));
            assert_eq!(session_id, cache_key);
            assert_ne!(session_id, first);
        }
    }
    let result = s.finish().await;
    server.abort();
    result
}

mod limit;

pub(super) mod windows;

mod search;

mod account;

/// Quota projections require a registered model that uses the signed-in plan.
async fn register_plan_model(s: &butler_e2e::e2e::scenario::Scenario) -> Result<(), HarnessError> {
    let reply =
        s.gw.post(
            "/model-catalog/registered-models",
            json!({
                "provider_id":s.model.provider(), "model_id":s.model.model,
                "auth_type":"chatgpt_oauth"
            }),
        )
        .await?;
    assert!(reply.status < 300, "{}", reply.text);
    Ok(())
}
