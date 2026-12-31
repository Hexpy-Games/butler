use super::*;
use crate::manage_chats::access::unavailable;
use butler_e2e::e2e::{cassette::ResponseRecord, scenario::Access};

fn triage(body: &Value) -> Option<ResponseRecord> {
    let data = body["input"]
        .as_array()?
        .iter()
        .rev()
        .flat_map(|item| item["content"].as_array().into_iter().flatten().rev())
        .filter_map(|part| part["text"].as_str())
        .find_map(|text| text.rsplit_once("<connector-data>\n").map(|(_, data)| data));
    let Some(data) = data else {
        return Some(stub::answer());
    };
    let payload = serde_json::Deserializer::from_str(data)
        .into_iter::<Value>()
        .next()?
        .ok()?;
    let items: Vec<_> = payload["events"]
        .as_array()?
        .iter()
        .filter_map(|event| {
            let lane = event["snippet"].as_str()?;
            matches!(lane, "now" | "later" | "quiet")
                .then(|| json!({"event_id":event["event_id"],"lane":lane}))
        })
        .collect();
    if items.is_empty() {
        return Some(stub::answer());
    }
    stub::call(
        body,
        &json!({"name":"connector_triage","arguments":{"items":items}}),
    )
}

fn assistant_message_events(db: &rusqlite::Connection, turn_id: &str) -> rusqlite::Result<i64> {
    db.query_row(
        "SELECT count(*) FROM events WHERE turn_id=?1
         AND type IN ('message.created','message.updated','message.deleted')
         AND (json_extract(payload_json,'$.message.role')='assistant'
              OR json_extract(payload_json,'$.role')='assistant')",
        [turn_id],
        |row| row.get(0),
    )
}

#[tokio::test]
async fn quiet_arrivals_leave_nothing_in_the_chat() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("CONNECTOR-UNREPORTED")?;
    let root = package(&setup.sandbox.home, false)?;
    let s = setup.start().await?;
    install(&s, &root).await?;
    s.provider()?.set_chat_responder(triage);
    let id = connect(&s, "batch", 0.025).await?;
    account(&s, &id, "connected").await?;
    let mut later = event("later");
    later["snippet"] = "later".into();
    let mut quiet = event("quiet");
    quiet["snippet"] = "quiet".into();
    emit(&s, &id, vec![later, quiet]).await?;
    count(&s, "SELECT count(*) FROM turns WHERE state='delivered'", 1).await?;

    let turns = s.gw.turns("general").await?;
    let turn = &turns[0];
    assert_eq!(turn["quiet"], true);
    let turn_id = turn["id"].as_str().unwrap();
    {
        let db = db(&s);
        assert_eq!(
            db.query_row("SELECT quiet FROM turns WHERE id=?1", [turn_id], |row| row
                .get::<_, i64>(
                0
            ))?,
            1
        );
        assert_eq!(assistant_message_events(&db, turn_id)?, 0);
        assert_eq!(
            db.query_row(
                "SELECT count(*) FROM app_connector_events
                 WHERE (dedupe_key='later' AND lane='later') OR (dedupe_key='quiet' AND lane='quiet')",
                [],
                |row| row.get::<_, i64>(0),
            )?,
            2
        );
    }
    assert!(
        !s.gw
            .messages("general")
            .await?
            .iter()
            .any(|m| m["role"] == "assistant")
    );
    let sessions = s.gw.get("/sessions").await?.data()["sessions"].clone();
    let general = sessions
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "general")
        .unwrap();
    assert_eq!(general["unread"], false);

    s.provider()?.set_chat_responder(stub::run);
    let before = s.provider()?.requests().len();
    let question = "What arrived?";
    let (id, turn) = s.turn("general", question).await?;
    assert_eq!(turn["state"], "delivered");
    assert!(
        s.gw.messages("general").await?.iter().any(|m| {
            m["turn_id"] == id && m["role"] == "assistant" && m["status"] == "delivered"
        })
    );
    // The later turn learns that something arrived, not what it said.
    let later = json!(s.provider()?.requests_since(before)).to_string();
    assert!(later.contains(question));
    assert!(later.contains("began with content from outside Butler"));
    assert!(
        !later.contains("Item later") && !later.contains("Item quiet"),
        "{later}"
    );
    s.finish().await
}

#[tokio::test]
async fn a_reply_begun_before_the_item_turned_quiet_never_shows() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("NT-08")?;
    let root = package(&setup.sandbox.home, false)?;
    let s = setup.start().await?;
    install(&s, &root).await?;
    s.provider()?.set_chat_responder(|body| {
        let input = body["input"].as_array()?;
        let done = |id: &str| {
            input.iter().any(|item| {
                item["type"] == "function_call_output" && item["call_id"] == id
            })
        };
        if done("resort") {
            return Some(stub::answer());
        }
        let data = input
            .iter()
            .rev()
            .flat_map(|item| item["content"].as_array().into_iter().flatten().rev())
            .filter_map(|part| part["text"].as_str())
            .find_map(|text| text.rsplit_once("<connector-data>\n").map(|(_, data)| data));
        let Some(data) = data else {
            return Some(stub::answer());
        };
        let payload = serde_json::Deserializer::from_str(data).into_iter::<Value>().next()?.ok()?;
        let event_id = payload["events"][0]["event_id"].as_str()?;
        if !done("call_connector") {
            return stub::call(body, &json!({"name":"connector_triage","arguments":{"items":[{"event_id":event_id,"lane":"now"}]}}));
        }
        let args = json!({"items":[{"event_id":event_id,"lane":"quiet"}]});
        let direct = butler_e2e::e2e::chatgpt_wire::functions(body)
            .any(|tool| tool["name"] == "connector_triage");
        let (name, args) = if direct {
            ("connector_triage", args)
        } else {
            ("tool_call", json!({"id":"native:connector_triage","arguments":args}))
        };
        Some(stub::responses(&[
            json!({"type":"message","id":"looking_again","role":"assistant","status":"completed","content":[{"type":"output_text","text":"Looking again.","annotations":[]}]}),
            json!({"type":"function_call","id":"resort","call_id":"resort","name":name,"status":"completed","arguments":args.to_string()}),
        ]))
    });
    let id = connect(&s, "batch", 0.025).await?;
    account(&s, &id, "connected").await?;
    emit(&s, &id, vec![event("quiet")]).await?;
    count(
        &s,
        "SELECT count(*) FROM turns WHERE state='delivered' AND quiet=1",
        1,
    )
    .await?;

    let turns = s.gw.turns("general").await?;
    let turn_id = turns[0]["id"].as_str().unwrap();
    assert_eq!(assistant_message_events(&db(&s), turn_id)?, 0);
    assert!(
        !s.gw
            .messages("general")
            .await?
            .iter()
            .any(|m| m["role"] == "assistant")
    );
    assert_eq!(
        db(&s).query_row(
            "SELECT lane FROM app_connector_events WHERE dedupe_key='quiet'",
            [],
            |row| row.get::<_, String>(0)
        )?,
        "quiet"
    );
    s.finish().await
}

#[tokio::test]
async fn an_item_to_tell_now_brings_the_reply() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("CONNECTOR-REPORT-NOW")?;
    let root = package(&setup.sandbox.home, false)?;
    let s = setup.start().await?;
    install(&s, &root).await?;
    s.provider()?.set_chat_responder(triage);
    let id = connect(&s, "batch", 0.025).await?;
    account(&s, &id, "connected").await?;
    let mut now = event("now");
    now["snippet"] = "now".into();
    let mut quiet = event("quiet");
    quiet["snippet"] = "quiet".into();
    emit(&s, &id, vec![now, quiet]).await?;
    count(&s, "SELECT count(*) FROM turns WHERE state='delivered'", 1).await?;
    let turns = s.gw.turns("general").await?;
    assert!(s.gw.messages("general").await?.iter().any(|m| {
        m["turn_id"] == turns[0]["id"]
            && m["role"] == "assistant"
            && m["status"] == "delivered"
            && m["initiated"]["kind"] == "connector_event"
    }));

    emit(&s, &id, vec![event("untriaged")]).await?;
    count(&s, "SELECT count(*) FROM turns WHERE state='delivered'", 2).await?;
    let turns = s.gw.turns("general").await?;
    assert!(s.gw.messages("general").await?.iter().any(|m| {
        m["turn_id"] == turns[1]["id"]
            && m["role"] == "assistant"
            && m["status"] == "delivered"
            && m["initiated"]["kind"] == "connector_event"
    }));
    s.finish().await
}

#[tokio::test]
async fn a_blocked_or_failed_turn_stays_visible() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("CONNECTOR-UNREPORTED-REFUSAL")?.access(Access::AskExceptReads);
    let root = package(&setup.sandbox.home, false)?;
    let s = setup.start().await?;
    install(&s, &root).await?;
    s.provider()?.set_chat_responder(|body| {
        if body["input"].as_array()?.iter().any(|item| {
            item["type"] == "function_call_output" && item["call_id"] == "call_connector"
        }) {
            stub::send(body)
        } else {
            triage(body)
        }
    });
    let id = connect(&s, "batch", 0.025).await?;
    account(&s, &id, "connected").await?;
    let mut quiet = event("blocked");
    quiet["snippet"] = "quiet".into();
    emit(&s, &id, vec![quiet]).await?;
    count(&s, "SELECT count(*) FROM turns WHERE state='delivered'", 1).await?;
    assert!(
        s.gw.messages("general")
            .await?
            .iter()
            .any(|m| { m["role"] == "assistant" && m["status"] == "delivered" })
    );
    assert!(
        s.provider()?
            .requests()
            .iter()
            .any(|r| r.to_string().contains("schedule_permission_required"))
    );

    s.provider()?.set_chat_responder(unavailable);
    emit(&s, &id, vec![event("failed")]).await?;
    count(&s, "SELECT count(*) FROM turns WHERE state='failed'", 1).await?;
    assert!(
        s.gw.messages("general")
            .await?
            .iter()
            .any(|m| { m["role"] == "assistant" && m["status"] == "failed" })
    );
    s.finish().await
}

#[tokio::test]
async fn a_refused_read_stays_visible() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("CONNECTOR-REFUSED-READ")?.access(Access::AskExceptReads);
    let path = setup.sandbox.root.join("outside.txt");
    fs::write(&path, "Outside the work folders")?;
    let root = package(&setup.sandbox.home, false)?;
    let s = setup.start().await?;
    install(&s, &root).await?;
    s.provider()?.set_chat_responder(|body| {
        let input = body["input"].as_array()?;
        let done = |id: &str| {
            input.iter().any(|item| {
                item["type"] == "function_call_output" && item["call_id"] == id
            })
        };
        if done("read_outside") {
            return Some(stub::answer());
        }
        if !done("call_connector") {
            return triage(body);
        }
        let args = stub::find_spec(&body["input"])?;
        let direct = butler_e2e::e2e::chatgpt_wire::functions(body)
            .any(|tool| tool["name"] == "read_file");
        let (name, args) = if direct {
            ("read_file", args)
        } else {
            ("tool_call", json!({"id":"native:read_file","arguments":args}))
        };
        Some(stub::response(
            &json!({"type":"function_call","id":"read_outside","call_id":"read_outside","name":name,"status":"completed","arguments":args.to_string()}),
        ))
    });
    let id = connect(&s, "batch", 0.025).await?;
    account(&s, &id, "connected").await?;
    let mut quiet = event("quiet");
    quiet["snippet"] = "quiet".into();
    let args = json!({"requests":[{"path":path}]});
    quiet["subject"] = format!("fixture-call:{args}").into();
    emit(&s, &id, vec![quiet]).await?;
    count(&s, "SELECT count(*) FROM turns WHERE state='delivered'", 1).await?;

    let turns = s.gw.turns("general").await?;
    assert!(s.gw.messages("general").await?.iter().any(|m| {
        m["turn_id"] == turns[0]["id"] && m["role"] == "assistant" && m["status"] == "delivered"
    }));
    assert!(
        s.provider()?
            .requests()
            .iter()
            .any(|r| r.to_string().contains("schedule_permission_required"))
    );
    s.finish().await
}

mod requires_e2e_fixtures {
    use super::*;
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
        sync::oneshot,
    };

    #[tokio::test]
    async fn a_restart_before_projection_stays_quiet() -> Result<(), HarnessError> {
        butler_e2e::gate!();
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
                let (phase, turn_id) = line.trim_end().split_once('\t').unwrap();
                let mut stream = reader.into_inner();
                if phase == "app_delivery"
                    && let Some(held) = held.take()
                {
                    held.send((turn_id.to_owned(), stream)).unwrap();
                } else {
                    stream.write_all(b"1").await.unwrap();
                }
            }
        });
        let setup = setup("CONNECTOR-UNREPORTED-RESTART")?.env("BUTLER_TEST_PAUSE_ADDR", &address);
        let root = package(&setup.sandbox.home, false)?;
        let mut s = setup.start().await?;
        install(&s, &root).await?;
        s.provider()?.set_chat_responder(triage);
        let id = connect(&s, "batch", 0.025).await?;
        account(&s, &id, "connected").await?;
        let mut quiet = event("quiet");
        quiet["snippet"] = "quiet".into();
        emit(&s, &id, vec![quiet]).await?;
        let (turn, held) = tokio::time::timeout(Duration::from_secs(30), pause)
            .await
            .unwrap()
            .unwrap();
        s.crash_and_restart().await?;
        drop(held);
        count(&s, "SELECT count(*) FROM turns WHERE state='delivered'", 1).await?;
        assert_eq!(
            db(&s).query_row("SELECT quiet FROM turns WHERE id=?1", [&turn], |row| row
                .get::<_, i64>(0))?,
            1
        );
        assert!(
            !s.gw
                .messages("general")
                .await?
                .iter()
                .any(|m| m["role"] == "assistant")
        );
        s.finish().await?;
        server.abort();
        Ok(())
    }
}
