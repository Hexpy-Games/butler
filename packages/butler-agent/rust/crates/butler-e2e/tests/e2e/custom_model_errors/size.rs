use super::*;

use butler_e2e::e2e::fake_servers::{LOCAL_MODEL, LocalCapabilities};
use std::time::Instant;

const CONTEXT_LIMIT: &str = "provider_context_limit_exceeded";

async fn register(
    s: &Scenario,
    server_url: &str,
    size: Option<u64>,
) -> Result<Value, HarnessError> {
    let mut body = json!({
        "provider_id": "local", "api_type": "openai_compatible", "platform": "custom",
        "server_url": server_url, "model_id": LOCAL_MODEL, "display_name": LOCAL_MODEL,
        "source": "manual"
    });
    if let Some(size) = size {
        body["context_window_tokens"] = json!(size);
    }
    let reply = s.gw.post("/model-catalog/local-models", body).await?;
    assert_eq!(reply.status, 201, "{}", reply.text);
    let model = reply.data()["model"].clone();
    let settings =
        s.gw.patch(
            "/settings",
            json!({"model": model["model_ref"], "access_mode": "full_access"}),
        )
        .await?;
    assert_eq!(settings.status, 200, "{}", settings.text);
    Ok(model)
}

async fn catalog_size(s: &Scenario) -> Result<Option<f64>, HarnessError> {
    let reply = s.gw.get("/model-catalog").await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    let model = reply.data()["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|model| model["model_id"] == LOCAL_MODEL)
        .unwrap();
    Ok(model["context_window_tokens"].as_f64())
}

async fn wait_for_generated_title(s: &Scenario) -> Result<(), HarnessError> {
    let initial = "Hello there.";
    let reply =
        s.gw.post(
            "/sessions",
            json!({"kind": "chat", "title": initial, "initial_message": initial}),
        )
        .await?;
    assert_eq!(reply.status, 201, "{}", reply.text);
    let chat = reply.data()["session"]["id"].as_str().unwrap();
    s.gw.say(chat, initial).await?;
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let reply = s.gw.get("/sessions").await?;
            if reply.data()["sessions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|session| {
                    session["id"] == chat
                        && session["title"]
                            .as_str()
                            .is_some_and(|title| title != initial)
                })
            {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("generated title missing")
}

#[tokio::test]
async fn unknown_size_is_asked_after_the_first_request() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let server = FakeServer::local_models(ChatBehavior {
        local_capabilities: LocalCapabilities {
            loaded_context: Some(4_096),
            ..LocalCapabilities::default()
        },
        ..ChatBehavior::default()
    })
    .await?;
    let s = with_local_server("CUSTOM-UNKNOWN-SIZE", &server).await?;
    let model = register(&s, &server.base_url, None).await?;
    assert!(model["context_window_tokens"].is_null(), "{model}");
    let (answer, _) = failed_turn(&s, "Hello there.", CONTEXT_LIMIT).await?;
    assert!(
        server
            .chat_requests()
            .iter()
            .any(|request| request["tools"].is_array())
    );
    assert_eq!(
        answer,
        "This request is larger than the model's context. Shorten it or, for a Custom model, check the context size on its server and in model settings."
    );
    assert_eq!(catalog_size(&s).await?, None);

    wait_for_generated_title(&s).await?;
    assert_eq!(catalog_size(&s).await?, None);

    server.set_local_capabilities(LocalCapabilities {
        loaded_context: Some(131_072),
        ..LocalCapabilities::default()
    });
    let (turn, _) = turn(&s, "Hello again.").await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    assert_eq!(catalog_size(&s).await?, Some(131_072.0));
    s.finish().await
}

#[tokio::test]
async fn a_failed_size_lookup_is_repeated() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let capabilities = LocalCapabilities {
        input_modalities: Some(vec!["text".into()]),
        loaded_context: Some(131_072),
        ps_delay: Some(Duration::from_secs(5)),
        ..LocalCapabilities::default()
    };
    let server = FakeServer::local_models(ChatBehavior {
        local_capabilities: capabilities.clone(),
        ..ChatBehavior::default()
    })
    .await?;
    let s = with_local_server("CUSTOM-SIZE-LOOKUP-RETRY", &server).await?;
    register(&s, &server.base_url, None).await?;
    let (first, _) = turn(&s, "Hello there.").await?;
    assert_eq!(turn_state(&first), "delivered", "{first}");
    assert_eq!(catalog_size(&s).await?, None);

    server.set_local_capabilities(LocalCapabilities {
        ps_delay: None,
        ..capabilities
    });
    let (second, _) = turn(&s, "Hello again.").await?;
    assert_eq!(turn_state(&second), "delivered", "{second}");
    assert_eq!(catalog_size(&s).await?, Some(131_072.0));
    s.finish().await?;

    let server = FakeServer::local_models(ChatBehavior {
        local_capabilities: LocalCapabilities {
            input_modalities: Some(vec!["text".into()]),
            ..LocalCapabilities::default()
        },
        ..ChatBehavior::default()
    })
    .await?;
    let s = with_local_server("CUSTOM-SIZE-UNSTATED", &server).await?;
    register(&s, &server.base_url, None).await?;
    for text in ["Hello there.", "Hello again."] {
        let (ended, _) = turn(&s, text).await?;
        assert_eq!(turn_state(&ended), "delivered", "{ended}");
    }
    assert_eq!(
        server
            .seen()
            .iter()
            .filter(|seen| seen.path == "/api/ps")
            .count(),
        1
    );
    s.finish().await
}

#[tokio::test]
async fn stop_ends_the_size_lookup() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let server = FakeServer::local_models(ChatBehavior {
        local_capabilities: LocalCapabilities {
            input_modalities: Some(vec!["text".into()]),
            loaded_context: Some(131_072),
            ps_delay: Some(Duration::from_secs(5)),
            ..LocalCapabilities::default()
        },
        ..ChatBehavior::default()
    })
    .await?;
    let s = with_local_server("CUSTOM-SIZE-LOOKUP-STOP", &server).await?;
    register(&s, &server.base_url, None).await?;
    let accepted = s.gw.say("general", "Hello there.").await?;
    let id = s.gw.accepted_turn(&accepted).await?;
    tokio::time::timeout(Duration::from_secs(30), async {
        while !server.seen().iter().any(|seen| seen.path == "/api/ps") {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("size lookup did not start");
    let started = Instant::now();
    let reply = s.gw.post(&format!("/turns/{id}/cancel"), json!({})).await?;
    assert_eq!(reply.status, 202, "{}", reply.text);
    let ended =
        s.gw.wait_terminal("general", &id, Duration::from_secs(30))
            .await?;
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_millis(1500),
        "Stop took {elapsed:?} with a 2 s size lookup limit"
    );
    assert_eq!(turn_state(&ended), "cancelled", "{ended}");
    assert_eq!(catalog_size(&s).await?, None);
    s.finish().await
}

#[tokio::test]
async fn too_small_a_size_is_one_failure() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let server = FakeServer::local_models(ChatBehavior::default()).await?;
    let s = with_local_server("CUSTOM-SMALL-SIZE", &server).await?;
    register(&s, &server.base_url, Some(16_384)).await?;
    failed_turn(&s, "Hello there.", CONTEXT_LIMIT).await?;
    assert!(
        !server
            .chat_requests()
            .iter()
            .any(|request| request["tools"].is_array())
    );

    for (size, body) in [
        (
            None,
            json!({"error":{
                "code":400,
                "message":"request (26000 tokens) exceeds the available context size (16384 tokens), try increasing it",
                "type":"exceed_context_size_error",
                "n_prompt_tokens":26000,
                "n_ctx":16384
            }}),
        ),
        (
            Some(131_072),
            json!({"error":"The number of tokens to keep from the initial prompt is greater than the context length."}),
        ),
    ] {
        let server = FakeServer::local_models(ChatBehavior {
            refuse_tools: Some(body),
            ..ChatBehavior::default()
        })
        .await?;
        let s = with_local_server("CUSTOM-SIZE-REFUSAL", &server).await?;
        register(&s, &server.base_url, size).await?;
        failed_turn(&s, "Hello there.", CONTEXT_LIMIT).await?;
        assert_eq!(
            server
                .chat_requests()
                .iter()
                .filter(|request| request["tools"].is_array())
                .count(),
            1
        );
        assert_eq!(catalog_size(&s).await?, size.map(|size| size as f64));
        s.finish().await?;
    }
    s.finish().await
}
