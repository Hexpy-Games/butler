mod requires_e2e_fixtures {
    #![allow(clippy::unwrap_used, reason = "test assertions")]

    use butler_e2e::e2e::{HarnessError, cassette::Cassette, gateway::turn_state, scenario::Setup};
    use std::time::{Duration, Instant};

    const Q: &str = "Write the numbers from one to twelve as English words, separated by single spaces, and nothing else.";
    const Q2: &str = "Reply with exactly the word: after-stop";

    #[tokio::test]
    async fn stored_final_that_cannot_be_read_fails_the_turn() -> Result<(), HarnessError> {
        butler_e2e::gate!();
        let mut s = Setup::new("PERMANENT-TURN-ERROR")?
            .stub_cassette(Cassette::load("TURN-03")?)
            .env("BUTLER_E2E_TIER", "stub")
            .env("BUTLER_E2E_HOLD_DELIVERY", "before")
            .start()
            .await?;
        let chat = "general";
        let a = s.gw.say_turn(chat, Q).await?;
        let timeout = Duration::from_secs(30);
        let held = s.sandbox.data.join("e2e-delivery-held");
        let deadline = Instant::now() + timeout;
        while std::fs::read_to_string(&held).ok().as_deref() != Some(a.as_str()) {
            assert!(
                Instant::now() < deadline,
                "delivery barrier was not reached"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let db_path = s.sandbox.data.join("agent-runtime/btcc.sqlite");
        let db = rusqlite::Connection::open(&db_path)?;
        assert_eq!(
            db.execute(
                "UPDATE btcc_turns SET final_payload_json=json_set(final_payload_json,'$.ref.id','') WHERE turn_id=?1",
                [&a],
            )?,
            1
        );
        drop(db);

        s.agent.launch.set_env("BUTLER_E2E_HOLD_DELIVERY", "");
        s.crash_and_restart().await?;
        let failed = s.gw.wait_terminal(chat, &a, timeout).await?;
        assert_eq!(turn_state(&failed), "failed", "{failed}");
        let db = rusqlite::Connection::open(&db_path)?;
        assert_eq!(
            db.query_row(
                "SELECT semantic_state, final_payload_json IS NULL FROM btcc_turns WHERE turn_id=?1",
                [&a],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?)),
            )?,
            ("cancelled".into(), true)
        );
        drop(db);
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
        let b = s.gw.say_turn(chat, Q2).await?;
        let delivered = s.gw.wait_terminal(chat, &b, timeout).await?;
        assert_eq!(turn_state(&delivered), "delivered", "{delivered}");
        s.finish().await
    }
}
