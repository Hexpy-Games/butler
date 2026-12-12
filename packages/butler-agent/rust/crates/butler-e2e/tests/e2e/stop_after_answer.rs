mod requires_e2e_fixtures {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        reason = "test assertions"
    )]

    use butler_e2e::e2e::{
        HarnessError,
        gateway::{TERMINAL, turn_state},
        scenario::Setup,
    };
    use rusqlite::OptionalExtension;
    use serde_json::json;
    use std::time::{Duration, Instant};
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
        sync::oneshot,
    };

    const Q: &str = "Write the numbers from one to twelve as English words, separated by single spaces, and nothing else.";
    const Q2: &str = "Reply with exactly the word: after-stop";

    #[tokio::test]
    async fn stop_while_answer_is_delivering_ends_the_turn() -> Result<(), HarnessError> {
        butler_e2e::gate!();
        stop_after_answer("delivery_inserted", "already_finalizing").await
    }

    #[tokio::test]
    async fn stop_after_runtime_delivered_ends_the_turn() -> Result<(), HarnessError> {
        butler_e2e::gate!();
        stop_after_answer("app_delivery", "already_delivered").await
    }

    async fn stop_after_answer(point: &'static str, btcc_status: &str) -> Result<(), HarnessError> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?.to_string();
        let (held, pause) = oneshot::channel();
        let server = tokio::spawn(async move {
            let mut held = Some(held);
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                reader.read_line(&mut line).await.unwrap();
                let (seen, turn_id) = line.trim_end().split_once('\t').unwrap();
                let mut stream = reader.into_inner();
                if seen == point
                    && let Some(held) = held.take()
                {
                    held.send((turn_id.to_owned(), stream)).unwrap();
                } else {
                    stream.write_all(b"1").await.unwrap();
                }
            }
        });
        let s = Setup::new("STOP-AFTER-ANSWER")?
            .cassette("TURN-03")
            .replay_only()
            .env("BUTLER_TEST_PAUSE_ADDR", &address)
            .start()
            .await?;
        let chat = "general";
        let turn = s.gw.say_turn(chat, Q).await?;
        let timeout = Duration::from_secs(30);
        let (held_turn, mut held) = tokio::time::timeout(timeout, pause).await.unwrap().unwrap();
        assert_eq!(held_turn, turn);
        let cancel =
            s.gw.post(&format!("/turns/{turn}/cancel"), json!({}))
                .await?;
        assert_eq!(cancel.status, 202, "{}", cancel.text);
        let stopped_at = Instant::now();
        let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
        loop {
            let status: Option<String> = db
                .query_row(
                    "SELECT status FROM btcc_stop_requests WHERE turn_id=?1",
                    [&turn],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(status) = status {
                assert_eq!(status, btcc_status);
                break;
            }
            assert!(stopped_at.elapsed() < timeout, "BTCC did not answer Stop");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let stopped = s.gw.wait_terminal(chat, &turn, timeout).await?;
        assert_eq!(turn_state(&stopped), "cancelled", "{stopped}");
        let stop_ms = stopped_at.elapsed().as_millis();

        held.write_all(b"1").await?;
        let root = s.sandbox.data.join("runtime/inbound-events");
        let deadline = Instant::now() + timeout;
        while ["pending", "processing"].iter().any(|state| {
            std::fs::read_dir(root.join(state))
                .unwrap()
                .next()
                .is_some()
        }) {
            assert!(Instant::now() < deadline, "inbound events did not drain");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let final_turn = s.gw.turn(chat, &turn).await?.unwrap();
        let state = turn_state(&final_turn);
        assert!(TERMINAL.contains(&state), "{final_turn}");
        let messages = s.gw.messages(chat).await?;
        let assistant_status = messages
            .iter()
            .find(|m| m["turn_id"] == turn && m["role"] == "assistant")
            .map(|m| &m["status"]);
        eprintln!(
            "{point}: Stop settled in {stop_ms} ms, final state={state}, assistant status={assistant_status:?}"
        );

        let next = s.gw.say_turn(chat, Q2).await?;
        let next = s.gw.wait_terminal(chat, &next, timeout).await?;
        assert_eq!(turn_state(&next), "delivered", "{next}");
        s.finish().await?;
        server.abort();
        Ok(())
    }
}
