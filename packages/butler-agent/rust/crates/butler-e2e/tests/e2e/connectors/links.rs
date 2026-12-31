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

    let ordinary = format!("https://delivered.invalid/{}", "news/".repeat(34));
    let long = format!("https://delivered.invalid/{}", "news/".repeat(60));
    for (n, url, asks) in [
        (1, "https://delivered.invalid/open?item=7", true),
        (2, "https://delivered.invalid/article", false),
        (3, "https://example.com/open?item=7", true),
        (4, ordinary.as_str(), false),
        (5, long.as_str(), true),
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
            format!("Links: https://delivered.invalid/open?item=7 {url} fixture-call:{spec}")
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

fn plans(body: &Value) -> Option<ResponseRecord> {
    if !planning(body) {
        return respond(body);
    }
    let plan = json!({"depth":"quick","intent":"research","scope":"single_topic","decomposition":[],
        "queries":[{"query":"opening hours","purpose":"scan","priority":"normal"}],
        "verificationRequired":false});
    Some(stub::response(&crate::steward_presentation::stub::message(
        &plan.to_string(),
    )))
}

fn planning(body: &Value) -> bool {
    body["instructions"]
        .as_str()
        .is_some_and(|text| text.contains("Smart Search Planning"))
}

/// The first search of a delivered item is planned from the checked query alone.
#[tokio::test]
async fn searches_in_a_delivered_item_send_only_checked_words() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("CONNECTOR-SEARCH-WORDS")?.access(Access::FullAccess);
    let root = package(&setup.sandbox.home, false)?;
    let s = setup.start().await?;
    configure_web_search(&s)?;
    let config_path = s.sandbox.data.join("butler.config.json");
    let mut config: Value = serde_json::from_slice(&fs::read(&config_path)?)?;
    config["webSearch"]["planning"] = json!({"enabled":true});
    fs::write(config_path, serde_json::to_vec(&config)?)?;
    install(&s, &root).await?;
    let id = connect(&s, "immediate", 10.0).await?;
    account(&s, &id, "connected").await?;
    s.provider()?.set_chat_responder(plans);

    let many = ["news.invalid/a/b/c"; 20].join(" OR ");
    let sites = vec!["news.invalid"; 40];
    for (n, arguments, asks) in [
        (1, json!({"query":"museum opening hours"}), false),
        (2, json!({"query":many}), true),
        (3, json!({"query":"museum","allowed_domains":sites}), true),
    ] {
        let search = format!("search-{n}");
        let spec = json!({"id":search,"name":"web_search","arguments":arguments});
        let mut item = event(&format!("search-{n}"));
        item["snippet"] = format!("Reservation note fixture-call:{spec}").into();
        emit(&s, &id, vec![item]).await?;
        count(
            &s,
            "SELECT count(*) FROM turns WHERE state IN ('delivered','failed','cancelled')",
            n,
        )
        .await?;
        let output = crate::manage_chats::stub::result(&s, &search).to_string();
        assert_eq!(
            output.contains("schedule_permission_required"),
            asks,
            "{output}"
        );
        // Only the first search passes; it is the one planned.
        let requests = s.provider()?.requests();
        let planned: Vec<_> = requests.iter().filter(|body| planning(body)).collect();
        assert_eq!(planned.len(), 1);
        let input = planned[0]["input"].to_string();
        assert!(input.contains("museum opening hours"), "{input}");
        assert!(!input.contains("Reservation note"), "{input}");
    }
    s.finish().await
}
