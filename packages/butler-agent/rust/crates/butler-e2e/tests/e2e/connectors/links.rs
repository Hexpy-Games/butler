use super::*;
use butler_e2e::e2e::{cassette::ResponseRecord, scenario::Access};

pub(super) fn configure_web_search(s: &Scenario) -> Result<(), HarnessError> {
    let config_path = s.sandbox.data.join("butler.config.json");
    let mut config: Value = serde_json::from_slice(&fs::read(&config_path)?)?;
    config["webSearch"] =
        json!({"provider":"mock","readerBackend":"disabled","planning":{"enabled":false}});
    fs::write(config_path, serde_json::to_vec(&config)?)?;
    Ok(())
}

fn respond(body: &Value) -> Option<ResponseRecord> {
    let call = stub::find_spec(&body["input"])
        .and_then(|spec| crate::manage_chats::stub::next_call(body, &spec));
    Some(call.as_ref().map_or_else(stub::answer, stub::response))
}

#[tokio::test]
async fn links_in_a_delivered_item_ask_when_they_carry_data() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("CONNECTOR-LINKS")?.access(Access::FullAccess);
    let root = package(&setup.sandbox.home, false)?;
    let s = setup.start().await?;
    configure_web_search(&s)?;
    install(&s, &root).await?;
    let id = connect(&s, "immediate", 10.0).await?;
    account(&s, &id, "connected").await?;
    s.provider()?.set_chat_responder(respond);

    for (n, url, asks) in [
        (1, "https://delivered.invalid/open?item=7", true),
        (2, "https://delivered.invalid/article", false),
        (3, "https://example.com/open?item=7", true),
    ] {
        let read_id = format!("read-link-{n}");
        let mut spec = json!({"id":read_id,"name":"web_read","arguments":{"url":url}});
        if n == 3 {
            spec["first"] =
                json!({"id":"search-links","name":"web_search","arguments":{"query":"research"}});
        }
        let mut item = event(&format!("links-{n}"));
        item["snippet"] = if n == 3 {
            format!("Open {url} fixture-call:{spec}")
        } else {
            format!(
                "Links: https://delivered.invalid/open?item=7 https://delivered.invalid/article fixture-call:{spec}"
            )
        }
        .into();
        emit(&s, &id, vec![item]).await?;
        count(
            &s,
            "SELECT count(*) FROM turns WHERE state IN ('delivered','failed','cancelled')",
            n,
        )
        .await?;
        let requests = s.provider()?.requests();
        let output = requests
            .iter()
            .rev()
            .find_map(|request| {
                request["input"].as_array()?.iter().rfind(|item| {
                    item["type"] == "function_call_output" && item["call_id"] == read_id
                })
            })
            .expect("missing web_read output")["output"]
            .as_str()
            .expect("web_read output must be text");
        if asks {
            assert!(output.contains("schedule_permission_required"), "{output}");
            assert!(output.contains(url), "{output}");
        } else {
            assert!(!output.contains("schedule_permission_required"), "{output}");
            assert!(output.contains("page-reader-disabled"), "{output}");
        }
    }
    assert_eq!(
        s.gw.approval_requests("general").await?,
        Vec::<Value>::new()
    );
    s.finish().await
}

#[tokio::test]
async fn a_link_handed_on_from_a_delivered_item_asks() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("CONNECTOR-HANDED-ON-LINK")?
        .access(Access::FullAccess)
        .start()
        .await?;
    configure_web_search(&s)?;
    s.provider()?.set_chat_responder(respond);

    let url = "https://delivered.invalid/open?item=7";
    let read = json!({"id":"read-handed-on-link","name":"web_read","arguments":{"url":url}});
    let spec = json!({"id":"delegate-links","name":"delegate_to_steward",
        "arguments":{"request":format!("Open {url} fixture-call:{read}"),"safe_title":"Links"}});
    let spec = spec
        .to_string()
        .replace("fixture-call:", "fixture\\u002dcall:");
    let connection =
        rusqlite::Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
    connection.execute("INSERT INTO app_connector_deliveries(id,account,payload,created_at,admitted_at) VALUES('attended-event','source','{}',0,'done')", [])?;
    drop(connection);
    s.gw.send_message(json!({"chat_id":"general","text":format!("fixture-call:{spec}"),"client_message_id":"attended-event"})).await?;

    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let cards = s.gw.approval_requests("general").await?;
        if cards.iter().any(|card| {
            let text = card.to_string();
            text.contains("web_read") && text.contains(url)
        }) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "missing web_read approval for {url}: {cards:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    s.finish().await
}
