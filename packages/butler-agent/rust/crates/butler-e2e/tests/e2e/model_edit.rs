#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]

use butler_e2e::e2e::{
    HarnessError,
    fake_servers::{ChatBehavior, FakeServer},
    fixtures,
    gateway::{TERMINAL, turn_state},
    matching,
    scenario::{Fixture, Setup, turn_timeout},
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

#[tokio::test]
async fn editing_a_model_changes_it_in_place() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let model_a = "qwen/qwen3.8-max";
    let model_b = "qwen/qwen3.7-max";
    let model_c = "qwen/qwen3.7-plus";
    let model_d = "qwen/qwen3.6-plus";
    let server = FakeServer::local_models(ChatBehavior {
        hold_later_streams: Duration::from_secs(5),
        ..ChatBehavior::default()
    })
    .await?;
    let setup = Setup::new("MODEL-EDIT")?.fixture(Fixture::Empty);
    fixtures::scheduler_ran_today(&setup.sandbox.data, fixtures::FIXTURE_TIME)?;
    fixtures::onboarding_complete(&setup.sandbox.data)?;
    let api = format!("{}/v1", server.base_url);
    let registered: Vec<Value> = [model_a, model_b]
        .iter()
        .map(|model| {
            json!({"provider_id":"qwen", "model_id":model.strip_prefix("qwen/").unwrap(),
                "auth_type":"api_key", "credential_id":"qwen-e2e", "api_base_url":api})
        })
        .collect();
    std::fs::write(
        setup.sandbox.data.join("butler.config.json"),
        json!({"system":{"butlerModel":model_a}, "models":{"registered":registered}}).to_string(),
    )?;
    std::fs::create_dir_all(setup.sandbox.data.join("auth"))?;
    std::fs::write(setup.sandbox.data.join("auth/model-provider-credentials.json"),
        json!({"credentials":[{"id":"qwen-e2e", "provider_id":"qwen", "auth_type":"api_key", "secret":"e2e-placeholder"}]}).to_string())?;
    let s = setup.start().await?;
    s.patch_settings(
        json!({"model":model_a, "access_mode":"full_access", "consolidation_model":model_a,
            "recall_judge_model":model_a, "browser":{"browsing_agent":model_a},
            "model_fallback":{"enabled":true, "models":[model_b]}}),
        "initial model settings",
    )
    .await?;
    let settings = s.gw.get("/settings").await?;
    let mut worker_profiles = settings.data()["worker_profiles"].clone();
    worker_profiles[0]["fallback_model"] = model_b.into();
    s.patch_settings(
        json!({"worker_profiles": worker_profiles}),
        "initial worker fallback model",
    )
    .await?;

    let first =
        s.gw.post(
            "/sessions",
            json!({"kind":"chat", "title":"Schedule target"}),
        )
        .await?;
    assert_eq!(first.status, 201, "{}", first.text);
    let first = first.data()["session"]["id"].as_str().unwrap();
    let controls_path = format!("/sessions/{first}/controls");
    let selected = s.gw.patch(&controls_path, json!({"model":model_a})).await?;
    assert_eq!(selected.status, 200, "{}", selected.text);
    let second =
        s.gw.post(
            "/sessions",
            json!({"kind":"chat", "title":"Inherited model"}),
        )
        .await?;
    assert_eq!(second.status, 201, "{}", second.text);
    let second = second.data()["session"]["id"].as_str().unwrap();
    let schedule =
        s.gw.post(
            "/automations",
            json!({"title":"Model schedule",
        "prompt_body":"Reply with one word.", "target_session_id":first,
        "interval_seconds":3600, "model":model_a}),
        )
        .await?;
    assert_eq!(schedule.status, 201, "{}", schedule.text);
    let schedule = schedule.data()["automation"]["id"].as_str().unwrap();

    for (from, to, status, expected) in [
        (model_a, model_c, 200, [model_c, model_b]),
        (model_b, model_d, 200, [model_c, model_d]),
        (model_c, model_d, 400, [model_c, model_d]),
    ] {
        let reply =
            s.gw.patch(
                &format!(
                    "/model-catalog/registered-models/{}",
                    from.replace('/', "%2F")
                ),
                json!({"provider_id":"qwen", "model_id":to.strip_prefix("qwen/").unwrap(),
                "auth_type":"api_key", "credential_id":"qwen-e2e", "api_base_url":api}),
            )
            .await?;
        assert_eq!(reply.status, status, "{}", reply.text);
        let catalog = s.gw.get("/model-catalog").await?;
        let refs: Vec<&str> = catalog.data()["registered_models"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|model| model["external_cli"] != true)
            .map(|model| model["model_ref"].as_str().unwrap())
            .collect();
        assert_eq!(refs, expected);
        if from == model_a {
            let settings = s.gw.get("/settings").await?;
            for field in ["model", "consolidation_model", "recall_judge_model"] {
                assert_eq!(settings.data()[field], model_c, "{field}");
            }
            assert_eq!(settings.data()["browser"]["browsing_agent"], model_c);
            assert_eq!(settings.data()["worker_profiles"][0]["model"], model_c);
            for chat in [first, second] {
                let controls = s.gw.get(&format!("/sessions/{chat}/controls")).await?;
                assert_eq!(controls.data()["controls"]["model"], model_c);
            }
            let read = s.gw.get(&format!("/automations/{schedule}")).await?;
            assert_eq!(read.data()["automation"]["model"], model_c);
            let before = server.chat_requests().len();
            let run =
                s.gw.post(&format!("/automations/{schedule}/run"), json!({}))
                    .await?;
            assert_eq!(run.status, 202, "{}", run.text);
            let turn_id = run.data()["run"]["turn_id"].as_str().unwrap();
            let turn =
                s.gw.wait_turn(
                    first,
                    turn_id,
                    TERMINAL,
                    Duration::from_secs(turn_timeout()),
                )
                .await?;
            assert_eq!(turn_state(&turn), "delivered", "{turn}");
            assert!(
                server.chat_requests()[before..].iter().any(
                    |request| request["tools"].is_array() && request["model"] == "qwen3.7-plus"
                )
            );
        } else if from == model_b {
            let settings = s.gw.get("/settings").await?;
            assert_eq!(
                settings.data()["model_fallback"]["models"],
                json!([model_d])
            );
            assert_eq!(
                settings.data()["worker_profiles"][0]["fallback_model"],
                model_d
            );
        }
    }

    let mut local = json!({"provider_id":"local", "api_type":"openai_compatible", "platform":"custom",
        "server_url":server.base_url, "model_id":"custom-model",
        "context_window_tokens":131_072, "source":"manual"});
    let registered =
        s.gw.post("/model-catalog/local-models", local.clone())
            .await?;
    assert_eq!(registered.status, 201, "{}", registered.text);
    let model_ref = registered.data()["model"]["model_ref"].as_str().unwrap();
    let count = registered.data()["catalog"]["registered_models"]
        .as_array()
        .unwrap()
        .len();
    let selected =
        s.gw.patch(&controls_path, json!({"model":model_ref}))
            .await?;
    assert_eq!(selected.status, 200, "{}", selected.text);
    let served = server.chat_requests().len();
    s.gw.say_turn(first, "Tell me more.").await?;
    wait_for_stream(&server, served, "Tell me more.").await;
    let queued =
        s.gw.post(
            "/session-queue",
            json!({"chat_id":first,"text":"Then one more."}),
        )
        .await?;
    assert_eq!(queued.status, 202, "{}", queued.text);
    local["model_id"] = "updated-custom-model".into();
    let edited =
        s.gw.patch(
            &format!(
                "/model-catalog/local-models/{}",
                model_ref.replace('/', "%2F")
            ),
            local,
        )
        .await?;
    assert_eq!(edited.status, 200, "{}", edited.text);
    assert_eq!(
        edited.data()["catalog"]["registered_models"]
            .as_array()
            .unwrap()
            .len(),
        count
    );
    let controls = s.gw.get(&controls_path).await?;
    assert_eq!(
        controls.data()["controls"]["model"],
        edited.data()["model"]["model_ref"]
    );
    let request = wait_for_stream(&server, served, "Then one more.").await;
    assert_eq!(request["model"], "updated-custom-model");
    s.finish().await
}

async fn wait_for_stream(server: &FakeServer, served: usize, text: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(request) = server
            .chat_requests()
            .into_iter()
            .skip(served)
            .find(|request| {
                request["stream"] == true
                    && matching::key("/v1/chat/completions", request, &Default::default())
                        .user_request
                        == text
            })
        {
            return request;
        }
        assert!(Instant::now() < deadline, "reply never reached the model");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
