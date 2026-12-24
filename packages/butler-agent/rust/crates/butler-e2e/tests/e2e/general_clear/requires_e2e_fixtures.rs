//! Clear waits for committed BTCC delivery after App cancellation.
use butler_e2e::e2e::fake_servers::{ChatBehavior, FakeServer, LOCAL_MODEL};
use butler_e2e::e2e::scenario::{Fixture, Scenario, Setup};
use butler_e2e::e2e::{HarnessError, fixtures};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    sync::mpsc,
};

struct DeliveryBarrier {
    events: mpsc::UnboundedReceiver<(String, TcpStream)>,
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
                    if let Some(turn) = line.strip_prefix("delivery_inserted\t") {
                        let turn = turn.trim_end().to_owned();
                        send.send((turn, reader.into_inner())).unwrap();
                    } else {
                        reader.into_inner().write_all(b"1").await.unwrap();
                    }
                });
            }
        });
        Ok((Self { events, server }, address))
    }

    async fn held(&mut self) -> (String, TcpStream) {
        tokio::time::timeout(Duration::from_secs(30), self.events.recv())
            .await
            .unwrap()
            .unwrap()
    }

    /// Releases every connection of `turn` as it arrives; parks all others.
    async fn release_only(&mut self, turn: &str, parked: &mut Vec<TcpStream>) {
        while let Some((held, mut stream)) = self.events.recv().await {
            if held == turn {
                stream.write_all(b"1").await.unwrap();
            } else {
                parked.push(stream);
            }
        }
    }
}

struct HeldTurn {
    barrier: DeliveryBarrier,
    server: FakeServer,
    s: Scenario,
    turn: String,
    held: TcpStream,
}

// A General turn stopped at the delivery barrier.
async fn held_turn(name: &str, chat: ChatBehavior) -> Result<HeldTurn, HarnessError> {
    let (mut barrier, address) = DeliveryBarrier::start().await?;
    let server = FakeServer::local_models(chat).await?;
    let setup = Setup::new(name)?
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
            json!({"model":model.data()["model"]["model_ref"], "access_mode":"full_access"}),
        )
        .await?;
    assert_eq!(settings.status, 200, "{}", settings.text);
    let turn = s.gw.say_turn("general", "Hello there.").await?;
    let (_, held) = barrier.held().await;
    Ok(HeldTurn {
        barrier,
        server,
        s,
        turn,
        held,
    })
}

#[tokio::test]
async fn clear_waits_for_committed_delivery_after_app_cancellation() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let HeldTurn {
        mut barrier,
        server: _server,
        s,
        turn,
        mut held,
    } = held_turn("GENERAL-CLEAR-FINALIZING", ChatBehavior::default()).await?;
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
            barrier.held().await.1.write_all(b"1").await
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

// A model that writes a file and delivers it before its default answer.
fn delivering_a_file() -> ChatBehavior {
    let call = |name: &str, args: Value| {
        json!({"role":"assistant","content":null,"tool_calls":[{"id":name,"type":"function",
            "function":{"name":name,"arguments":args.to_string()}}]})
    };
    ChatBehavior {
        script: vec![
            call("write_file", json!({"path":"trip.txt","content":"Trip"})),
            call(
                "deliver_files",
                json!({"files":[{"path":"trip.txt","title":"Trip"}]}),
            ),
        ],
        refuse_stream: true,
        ..ChatBehavior::default()
    }
}

// Waits until no handoff folder names `turn` as its owner.
async fn wait_reclaimed(s: &Scenario, turn: &str) -> Result<(), HarnessError> {
    let root = s
        .sandbox
        .data
        .join(butler_platform::data_paths::MESSAGE_HANDOFFS);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let mut owned = false;
        for folder in std::fs::read_dir(&root)? {
            let owner = std::fs::read_to_string(folder?.path().join(".turn"));
            owned |= owner.is_ok_and(|owner| owner.contains(turn));
        }
        if !owned {
            return Ok(());
        }
        assert!(Instant::now() < deadline, "handoff of {turn} remained");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn replies(s: &Scenario, chat: &str, turn: &str) -> Result<Vec<Value>, HarnessError> {
    let mut messages = s.gw.messages(chat).await?;
    messages.retain(|message| message["turn_id"] == turn && message["role"] == "assistant");
    Ok(messages)
}

#[tokio::test]
async fn general_clears_while_a_turn_never_settles_and_its_late_answer_lands_in_the_archive()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    let HeldTurn {
        mut barrier,
        server: _server,
        s,
        turn,
        mut held,
    } = held_turn("GENERAL-CLEAR-STUCK", delivering_a_file()).await?;
    let app = rusqlite::Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
    app.execute(
        "INSERT INTO app_session_deferred_actions VALUES('general',?1,'stop')",
        [&turn],
    )?;
    let clear =
        s.gw.post("/sessions/general/clear", json!({"title":"Stuck"}))
            .await?;
    assert_eq!(clear.status, 200, "{}", clear.text);
    let archive = clear.data()["archived_session"]["id"].as_str().unwrap();
    assert_eq!(s.gw.messages("general").await?, [] as [Value; 0]);
    assert_eq!(s.gw.turns("general").await?, [] as [Value; 0]);
    // A Stop waiting on the archived turn leaves General with it.
    let left: i64 = app.query_row(
        "SELECT COUNT(*) FROM app_session_deferred_actions WHERE chat_id='general'",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(left, 0);
    drop(app);
    // The streamed partial stays beside the failure line.
    let cut = replies(&s, archive, &turn).await?;
    let with = |status: &str| cut.iter().filter(|m| m["status"] == status).count();
    assert_eq!((with("failed"), with("delivered")), (1, 0), "{cut:?}");

    let next = s.gw.say_turn("general", "Hello again.").await?;
    let mut old = Vec::new();
    let delivered = tokio::select! {
        state = s.gw.wait_terminal("general", &next, Duration::from_secs(30)) => state?,
        () = barrier.release_only(&next, &mut old) => unreachable!("barrier closed"),
    };
    assert_eq!(delivered["state"], "delivered", "{delivered}");

    held.write_all(b"1").await?;
    for mut stream in old {
        stream.write_all(b"1").await?;
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        while let Ok((_, mut stream)) = barrier.events.try_recv() {
            stream.write_all(b"1").await?;
        }
        let late = replies(&s, archive, &turn).await?;
        if late.len() == 1
            && late[0]["status"] == "delivered"
            && late[0]["text"] == ChatBehavior::default().answer
        {
            // The delivered file's card is the one the archived reply names.
            let library_id = late[0]["artifacts"][0]["library_id"]
                .as_str()
                .unwrap_or_else(|| panic!("no card: {late:?}"));
            let card = s.gw.get(&format!("/library/{library_id}")).await?;
            assert_eq!(card.status, 200, "{}", card.text);
            assert!(card.text.contains("trip.txt"), "{}", card.text);
            wait_reclaimed(&s, &turn).await?;
            break;
        }
        assert!(Instant::now() < deadline, "late answer missing: {late:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let listed = s.gw.get("/artifacts?session_id=general").await?;
    assert_eq!(listed.status, 200, "{}", listed.text);
    assert_eq!(listed.data()["artifacts"], json!([]), "{}", listed.text);
    let messages = s.gw.messages("general").await?;
    assert_ne!(messages, [] as [Value; 0]);
    assert!(
        messages.iter().all(|message| message["turn_id"] == next),
        "{messages:?}"
    );
    s.finish().await
}
