//! Finished work is history, not pending work: General clears after a reply cut
//! short by an app quit, and after a delegated child delivered its answer.
use butler_e2e::e2e::cassette::Cassette;
use butler_e2e::e2e::fake_servers::{ChatBehavior, FakeServer, LOCAL_MODEL};
use butler_e2e::e2e::gateway::{TERMINAL, turn_state};
use butler_e2e::e2e::scenario::{Fixture, Setup};
use butler_e2e::e2e::{HarnessError, fixtures};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

#[tokio::test]
async fn general_clears_after_app_quit_interrupted_a_reply() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let server = FakeServer::local_models(ChatBehavior {
        hold_later_streams: Duration::from_secs(5),
        ..ChatBehavior::default()
    })
    .await?;
    let setup = Setup::new("GENERAL-CLEAR-INTERRUPTED")?
        .fixture(Fixture::Empty)
        .env("BUTLER_OLLAMA_BASE_URL", server.base_url.clone());
    fixtures::onboarding_complete(&setup.sandbox.data)?;
    fixtures::scheduler_ran_today(&setup.sandbox.data, fixtures::FIXTURE_TIME)?;
    let mut s = setup.start().await?;
    let model =
        s.gw.post(
            "/model-catalog/local-models",
            json!({
                "provider_id":"local", "api_type":"openai_compatible", "platform":"ollama",
                "server_url":server.base_url, "model_id":LOCAL_MODEL, "display_name":LOCAL_MODEL,
                "context_window_tokens":131_072, "source":"discovered"
            }),
        )
        .await?;
    assert_eq!(model.status, 201, "{}", model.text);
    let settings =
        s.gw.patch(
            "/settings",
            json!({"model":model.data()["model"]["model_ref"]}),
        )
        .await?;
    assert_eq!(settings.status, 200, "{}", settings.text);
    let first = s.gw.say_turn("general", "Hello there.").await?;
    s.gw.wait_terminal("general", &first, Duration::from_secs(30))
        .await?;
    let served = server.chat_requests().len();
    let cut_text = "Tell me more.";
    let cut = s.gw.say_turn("general", cut_text).await?;
    let deadline = Instant::now() + Duration::from_secs(20);
    // Background memory rounds share the server; wait for this reply's request.
    while !server.chat_requests().iter().skip(served).any(|request| {
        request["stream"] == true
            && butler_e2e::e2e::matching::key("/v1/chat/completions", request, &Default::default())
                .user_request
                == cut_text
    }) {
        assert!(Instant::now() < deadline, "reply never reached the model");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    s.crash_and_restart().await?;
    s.gw.wait_terminal("general", &cut, Duration::from_secs(30))
        .await?;
    assert!(s.gw.messages("general").await?.len() >= 3);
    let cleared =
        s.gw.post("/sessions/general/clear", json!({"title":"Interrupted"}))
            .await?;
    assert_eq!(cleared.status, 200, "{}", cleared.text);
    let archive = cleared.data()["archived_session"]["id"]
        .as_str()
        .expect("archived session id")
        .to_owned();
    assert_eq!(
        s.gw.messages("general").await?,
        [] as [serde_json::Value; 0]
    );
    assert!(s.gw.messages(&archive).await?.len() >= 3);
    let fresh = s.gw.say_turn("general", "A fresh start.").await?;
    s.gw.wait_terminal("general", &fresh, Duration::from_secs(30))
        .await?;
    let messages = s.gw.messages("general").await?;
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert_eq!(messages[0]["text"], "A fresh start.");
    let reply = s.gw.messages(&archive).await?;
    let failed = reply
        .iter()
        .find(|m| m["turn_id"] == cut.as_str() && m["role"] == "assistant");
    assert_ne!(failed.expect("archived failed reply")["retryable"], true);
    let retried = s.gw.post(&format!("/turns/{cut}/retry"), json!({})).await?;
    assert_eq!(retried.status, 409, "{}", retried.text);
    assert_eq!(s.gw.messages("general").await?.len(), 2);
    s.finish().await
}

#[tokio::test]
async fn general_clear_succeeds_after_delegated_child_delivers() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, _script, server) = crate::delegate_followup::stub::start(false).await?;
    let s = Setup::new("GENERAL-CLEAR-DELEGATED")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .start()
        .await?;
    s.turn("general", crate::delegate_followup::stub::OWNER)
        .await?;
    // The child's result reached the parent and every turn finished: the idle chat the owner clears.
    crate::delegate_followup::wait_first(&s).await?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let turns = s.gw.turns("general").await?;
        if turns.len() > 1 && turns.iter().all(|t| TERMINAL.contains(&turn_state(t))) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "general chat never settled: {turns:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let cleared =
        s.gw.post("/sessions/general/clear", json!({"title":"Delegated"}))
            .await?;
    assert_eq!(cleared.status, 200, "{}", cleared.text);
    let archive = cleared.data()["archived_session"]["id"]
        .as_str()
        .expect("archived session id")
        .to_owned();
    assert_eq!(s.gw.messages("general").await?, [] as [Value; 0]);
    assert!(
        s.gw.messages(&archive)
            .await?
            .iter()
            .any(|m| m["text"] == "원문 확인 결과를 정리했습니다.")
    );
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn general_clear_stops_a_running_steward() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = crate::delegate_followup::stub::start(true).await?;
    let s = Setup::new("GENERAL-CLEAR-STEWARD")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .start()
        .await?;
    s.turn("general", crate::delegate_followup::stub::OWNER)
        .await?;
    tokio::time::timeout(Duration::from_secs(30), script.held.notified())
        .await
        .expect("the Steward reached the held model call");
    let view = s.gw.get("/session-view?session_id=general").await?;
    let relation = view.data()["steward_children"][0]["relation"]["relation_id"]
        .as_str()
        .expect("Steward relation id");
    let cleared =
        s.gw.post("/sessions/general/clear", json!({"title":"Steward"}))
            .await?;
    assert_eq!(cleared.status, 200, "{}", cleared.text);
    script.release.notify_one();

    let btcc = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let delivered: Option<bool> = btcc.query_row(
            "SELECT (SELECT status FROM btcc_steward_results WHERE relation_id=?1)='cancelled' AND (SELECT status FROM btcc_subsession_outbox WHERE relation_id=?1)='delivered'",
            [relation],
            |row| row.get(0),
        )?;
        if delivered == Some(true) {
            break;
        }
        assert!(Instant::now() < deadline, "{}", s.agent.logs());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(s.gw.turns("general").await?, [] as [serde_json::Value; 0]);
    assert_eq!(
        s.gw.messages("general").await?,
        [] as [serde_json::Value; 0]
    );
    let app = rusqlite::Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
    let work_results: i64 = app.query_row(
        "SELECT count(*) FROM app_initiated_messages WHERE chat_id='general' AND kind='work_result' AND state<>'withdrawn'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(work_results, 0);
    s.finish().await?;
    server.abort();
    Ok(())
}
