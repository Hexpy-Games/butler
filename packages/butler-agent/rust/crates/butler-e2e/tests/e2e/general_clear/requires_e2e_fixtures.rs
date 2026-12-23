//! Clear waits for committed BTCC delivery after App cancellation.
use butler_e2e::e2e::fake_servers::{ChatBehavior, FakeServer, LOCAL_MODEL};
use butler_e2e::e2e::scenario::{Fixture, Setup};
use butler_e2e::e2e::{HarnessError, fixtures};
use serde_json::json;
use std::time::{Duration, Instant};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    sync::mpsc,
};

struct DeliveryBarrier {
    events: mpsc::UnboundedReceiver<TcpStream>,
    server: tokio::task::JoinHandle<()>,
}

impl Drop for DeliveryBarrier {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl DeliveryBarrier {
    async fn start() -> Result<(Self, String), HarnessError> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?.to_string();
        let (send, events) = mpsc::unbounded_channel();
        let server = tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let send = send.clone();
                tokio::spawn(async move {
                    let mut reader = BufReader::new(stream);
                    let mut line = String::new();
                    reader.read_line(&mut line).await.unwrap();
                    if line.starts_with("delivery_inserted\t") {
                        send.send(reader.into_inner()).unwrap();
                    } else {
                        reader.into_inner().write_all(b"1").await.unwrap();
                    }
                });
            }
        });
        Ok((Self { events, server }, address))
    }

    async fn held(&mut self) -> TcpStream {
        tokio::time::timeout(Duration::from_secs(30), self.events.recv())
            .await
            .unwrap()
            .unwrap()
    }
}

#[tokio::test]
async fn clear_waits_for_committed_delivery_after_app_cancellation() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut barrier, address) = DeliveryBarrier::start().await?;
    let server = FakeServer::local_models(ChatBehavior::default()).await?;
    let setup = Setup::new("GENERAL-CLEAR-FINALIZING")?
        .fixture(Fixture::Empty)
        .env("BUTLER_TEST_PAUSE_ADDR", address)
        .env("BUTLER_OLLAMA_BASE_URL", server.base_url.clone());
    fixtures::onboarding_complete(&setup.sandbox.data)?;
    fixtures::scheduler_ran_today(&setup.sandbox.data, fixtures::FIXTURE_TIME)?;
    let s = setup.start().await?;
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
    let turn = s.gw.say_turn("general", "Hello there.").await?;
    let mut held = barrier.held().await;
    let cancel =
        s.gw.post(&format!("/turns/{turn}/cancel"), json!({}))
            .await?;
    assert_eq!(cancel.status, 202, "{}", cancel.text);
    let app = butler_platform::sqlite::open_with_flags(
        s.sandbox.data.join("app-server/butler-client.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let (state, acknowledged) = app.query_row(
            "SELECT state, EXISTS(SELECT 1 FROM app_turn_cancel_outbox WHERE turn_id=?1 AND state IN ('accepted','completed')) FROM turns WHERE id=?1",
            [&turn],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?)),
        )?;
        if acknowledged {
            assert_eq!(state, "cancelling");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Stop acknowledgement missing: {state}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    drop(app);
    let queue = s.gw.get("/session-queue?chat_id=general").await?;
    assert!(
        queue.data()["queued_messages"]
            .as_array()
            .unwrap()
            .is_empty(),
        "{queue:?}"
    );
    // Stop preserves the committed answer. Release its old permit and re-entry.
    let (clear, released) = tokio::join!(
        s.gw.post("/sessions/general/clear", json!({"title":"Finalizing"})),
        async {
            held.write_all(b"1").await?;
            barrier.held().await.write_all(b"1").await
        }
    );
    released?;
    let clear = clear?;
    assert_eq!(clear.status, 200, "{}", clear.text);
    let archive = clear.data()["archived_session"]["id"].as_str().unwrap();
    let messages = s.gw.messages(archive).await?;
    assert!(
        messages.iter().any(|message| {
            message["turn_id"] == turn
                && message["role"] == "assistant"
                && message["status"] == "delivered"
                && message["text"] == ChatBehavior::default().answer
        }),
        "{messages:?}"
    );
    assert_eq!(
        s.gw.messages("general").await?,
        [] as [serde_json::Value; 0]
    );
    s.finish().await
}
