use super::*;
use butler_e2e::e2e::cassette::Cassette;

pub(super) fn cassette(url: &str, replies: &[String]) -> Result<Cassette, HarnessError> {
    let template = Cassette::load("TOOL-01")?;
    let mut c = Cassette::load("TOOL-01")?;
    c.exchanges.clear();
    let mut first = template.exchanges[0].clone();
    first.request.key.user_request = "Recover page task".into();
    first.request.key.round.clear();
    first.response = stub::response(&[stub::call(
        "browse",
        &json!({"goal":"Inspect page","url":url,"fields":["price"]}),
        "recover",
    )]);
    c.exchanges.push(first);
    for reply in replies {
        let mut exchange = template.exchanges[1].clone();
        exchange.request.key.user_request = "Inspect page".into();
        exchange.request.key.round.clear();
        exchange.response = stub::message(reply);
        c.exchanges.push(exchange);
    }
    let mut last = template.exchanges[1].clone();
    last.request.key.user_request = "Recover page task".into();
    last.request.key.round = vec!["function_call".into(), "function_call_output".into()];
    last.response = stub::message("Recovered or reported the last failure.");
    c.exchanges.push(last);
    Ok(c)
}

#[tokio::test]
async fn fenced_json_long_notes_and_stale_step_recover_with_feedback() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let act = json!({"notes":"가".repeat(2001),"next":{"act":{"steps":[{"action":"click","ref":"f0-e90"}]}}});
    let done = json!({"notes":"Price 12","next":{"done":{"fields":{"price":"12"},"evidence":[{"field":"price","quote":"Price 12"}],"summary":"Found price."}}});
    let s = Setup::new("BROWSE-RECOVERY")?
        .stub_cassette(cassette(
            "https://store.example/product-b",
            &[format!("Here:\n```json\n{act}\n```"), done.to_string()],
        )?)
        .start()
        .await?;
    let reply =
        s.gw.patch("/settings", json!({"browser":{"browsing_agent":"auto"}}))
            .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    let (host, _) = host::start_with_failures(&s, 1).await?;
    let (_, turn) = s.turn("general", "Recover page task").await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    let requests = s.provider()?.requests();
    let result = outputs(requests.last().unwrap()).pop().unwrap().0["output"].clone();
    assert_eq!(result["status"], "done", "{result}");
    assert_eq!(result["fields"]["price"], "12");
    assert_eq!(result["evidence"][0]["quote"], "Price 12");
    let second = requests.iter().filter(|r| executor(r)).nth(1).unwrap();
    let text = second["input"][0]["content"][0]["text"].as_str().unwrap();
    let scope: Value = serde_json::from_str(text.split_once("Current scope:\n").unwrap().1)?;
    assert_eq!(scope["notes"].as_str().unwrap().chars().count(), 2000);
    assert!(
        scope["notes_notice"]
            .as_str()
            .unwrap()
            .contains("cut at 2,000 characters")
    );
    assert!(scope["action_log"].to_string().contains("stale_ref"));
    assert!(
        scope["action_log"]
            .to_string()
            .contains("Observe again and use the new refs.")
    );
    assert!(scope["view"]["obs"].as_str().unwrap().ends_with("o2"));
    host.abort();
    let _ = host.await;
    s.finish().await
}

#[tokio::test]
async fn three_consecutive_unusable_replies_or_failed_steps_end_stuck() -> Result<(), HarnessError>
{
    butler_e2e::gate!();
    let act = json!({"notes":"","next":{"act":{"steps":[{"action":"click","ref":"f0-e90"}]}}})
        .to_string();
    for replies in [
        vec![act.clone(); 3],
        vec![
            "no object".into(),
            json!({"notes":"","next":{"unknown":{}}}).to_string(),
            json!({"notes":"","next":{"act":{"steps":[{"action":"click","ref":"absent"}]}}})
                .to_string(),
        ],
    ] {
        let s = Setup::new("BROWSE-THREE-FAILURES")?
            .stub_cassette(cassette("https://store.example/product-b", &replies)?)
            .start()
            .await?;
        let reply =
            s.gw.patch("/settings", json!({"browser":{"browsing_agent":"auto"}}))
                .await?;
        assert_eq!(reply.status, 200, "{}", reply.text);
        let (host, actions) = host::start_with_failures(&s, 3).await?;
        let (_, turn) = s.turn("general", "Recover page task").await?;
        assert_eq!(turn["state"], "delivered");
        let requests = s.provider()?.requests();
        let result = outputs(requests.last().unwrap()).pop().unwrap().0["output"].clone();
        assert_eq!(result["status"], "stuck", "{result}");
        assert_eq!(result["steps_used"], 3);
        assert_eq!(requests.iter().filter(|r| executor(r)).count(), 3);
        assert_eq!(actions.load(std::sync::atomic::Ordering::SeqCst), 0);
        let reason = result["summary"].to_string();
        assert!(
            reason.contains("stale_ref") || reason.contains("invalid_steps"),
            "{reason}"
        );
        host.abort();
        let _ = host.await;
        s.finish().await?;
    }
    Ok(())
}

#[tokio::test]
async fn page_alert_is_acknowledged_and_confirm_hands_off_with_its_text() -> Result<(), HarnessError>
{
    butler_e2e::gate!();
    let act = json!({"notes":"","next":{"act":{"steps":[{"action":"click","ref":"f0-e90"}]}}});
    let s = Setup::new("BROWSE-PAGE-DIALOGS")?
        .stub_cassette(cassette(
            "https://store.example/notice",
            &[act.to_string()],
        )?)
        .start()
        .await?;
    let reply =
        s.gw.patch("/settings", json!({"browser":{"browsing_agent":"auto"}}))
            .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    let (host, _) = host::start(&s).await?;
    let (_, turn) = s.turn("general", "Recover page task").await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    let requests = s.provider()?.requests();
    let first = requests.iter().find(|r| executor(r)).unwrap();
    let text = first["input"][0]["content"][0]["text"].as_str().unwrap();
    let scope: Value = serde_json::from_str(text.split_once("Current scope:\n").unwrap().1)?;
    assert_eq!(
        scope["action_log"][0]["page_dialog"]["message"], "Article removed",
        "{scope}"
    );
    let result = outputs(requests.last().unwrap()).pop().unwrap().0["output"].clone();
    assert_eq!(result["status"], "needs_approval", "{result}");
    assert_eq!(
        result["untrusted_content"]["dialog"]["message"],
        "Delete this?"
    );
    assert_eq!(result["handoff"]["tab"], "notice");
    host.abort();
    let _ = host.await;
    s.finish().await
}

#[tokio::test]
async fn nested_page_steps_pass_the_pre_tool_hook() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let act = json!({"notes":"","next":{"act":{"steps":[{"action":"click","ref":"f0-e90"}]}}});
    let setup = Setup::new("BROWSE-NESTED-HOOK")?.stub_cassette(cassette(
        "https://store.example/product-b",
        &[act.to_string(), act.to_string(), act.to_string()],
    )?);
    let deny = if butler_platform::command_sandbox::POSIX_SHELL {
        json!(["sh", "-c", "exit 1"])
    } else {
        json!(["cmd.exe", "/d", "/s", "/c", "exit 1"])
    };
    std::fs::write(
        setup.sandbox.data.join("hooks.json"),
        json!({"version":1,"hooks":[{"id":"guard","name":"Act guard","event":"PreToolUse",
            "type":"command","args":deny,"failClosed":true,"match":{"tools":["browser_act"]},
            "timeout_ms":10000}]})
        .to_string(),
    )?;
    let s = setup.start().await?;
    let reply =
        s.gw.patch("/settings", json!({"browser":{"browsing_agent":"auto"}}))
            .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    let (host, actions) = host::start(&s).await?;
    let (_, turn) = s.turn("general", "Recover page task").await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    let requests = s.provider()?.requests();
    let result = outputs(requests.last().unwrap()).pop().unwrap().0["output"].clone();
    assert_eq!(result["status"], "stuck", "{result}");
    assert!(
        result["summary"].to_string().contains("hook_denied"),
        "{result}"
    );
    assert_eq!(actions.load(std::sync::atomic::Ordering::SeqCst), 0);
    host.abort();
    let _ = host.await;
    s.finish().await
}

#[tokio::test]
async fn read_keeps_page_refs_and_unapproved_open_returns_to_executor() -> Result<(), HarnessError>
{
    butler_e2e::gate!();
    let replies = [
        json!({"notes":"","next":{"read":{"query":"가격 price","start_chunk":0}}}),
        json!({"notes":"","next":{"act":{"steps":[{"action":"click","ref":"f0-e90"}]}}}),
        json!({"notes":"","next":{"open":{"url":"https://store.example/search?q=lamp"}}}),
        json!({"notes":"Price 12","next":{"done":{"fields":{"price":"12"},"evidence":[{"field":"price","quote":"Price 12"}],"summary":"Found price."}}}),
    ]
    .map(|reply| reply.to_string());
    let s = Setup::new("BROWSE-READ-KEEPS-REFS")?
        .stub_cassette(cassette("https://store.example/product-b", &replies)?)
        .access(Access::AskExceptReads)
        .start()
        .await?;
    let reply =
        s.gw.patch("/settings", json!({"browser":{"browsing_agent":"auto"}}))
            .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    let (host, actions) = host::start(&s).await?;
    let (_, turn) = s.turn("general", "Recover page task").await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    let requests = s.provider()?.requests();
    let result = outputs(requests.last().unwrap()).pop().unwrap().0["output"].clone();
    assert_eq!(result["status"], "done", "{result}");
    assert_eq!(result["fields"]["price"], "12");
    let scopes: Vec<Value> = requests
        .iter()
        .filter(|r| executor(r))
        .map(|r| {
            let text = r["input"][0]["content"][0]["text"].as_str().unwrap();
            serde_json::from_str(text.split_once("Current scope:\n").unwrap().1).unwrap()
        })
        .collect();
    assert_eq!(scopes.len(), 4);
    assert!(scopes[1]["view"].to_string().contains("[f0-e90]"));
    assert!(scopes[1]["read"]["passages"].as_array().unwrap().len() > 1);
    assert_eq!(actions.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(
        scopes[3]["action_log"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["outcome"]["status"] == "not_opened"
                && entry["outcome"]["url"] == "https://store.example/search?q=lamp")
    );
    host.abort();
    let _ = host.await;
    s.finish().await
}

#[tokio::test]
async fn caller_url_that_needs_approval_returns_its_url() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let url = "https://store.example/search?q=lamp";
    // A clean turn opens any URL; after a first browse reads a page, the query URL needs approval.
    let stuck = json!({"notes":"","next":{"stuck":{"reason":"none","needs":"none"}}}).to_string();
    let mut c = cassette("https://store.example/product-b", &[stuck])?;
    let mut second = c.exchanges.last().unwrap().clone();
    second.response = stub::response(&[stub::call(
        "browse",
        &json!({"goal":"Inspect page","url":url,"fields":["price"]}),
        "second",
    )]);
    c.exchanges.last_mut().unwrap().request.key.round = ["function_call", "function_call_output"]
        .repeat(2)
        .into_iter()
        .map(Into::into)
        .collect();
    let at = c.exchanges.len() - 1;
    c.exchanges.insert(at, second);
    let s = Setup::new("BROWSE-CALLER-URL-APPROVAL")?
        .stub_cassette(c)
        .access(Access::AskExceptReads)
        .start()
        .await?;
    let reply =
        s.gw.patch("/settings", json!({"browser":{"browsing_agent":"auto"}}))
            .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    let (host, _) = host::start(&s).await?;
    let (_, turn) = s.turn("general", "Recover page task").await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    let requests = s.provider()?.requests();
    let result = outputs(requests.last().unwrap()).pop().unwrap().0["output"].clone();
    assert_eq!(result["status"], "needs_approval", "{result}");
    assert_eq!(result["handoff"], json!({"url":url}));
    assert_eq!(result["steps_used"], 0);
    assert_eq!(requests.iter().filter(|r| executor(r)).count(), 1);
    host.abort();
    let _ = host.await;
    s.finish().await
}

#[tokio::test]
async fn given_tab_stays_in_that_tab() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let replies = [
        json!({"notes":"","next":{"open":{"url":"https://store.example/other"}}}),
        json!({"notes":"Price 12","next":{"done":{"fields":{"price":"12"},"evidence":[{"field":"price","quote":"Price 12"}],"summary":"Found price."}}}),
    ]
    .map(|reply| reply.to_string());
    let mut c = cassette("https://store.example/product-b", &replies)?;
    c.exchanges[0].response = stub::response(&[stub::call(
        "browse",
        &json!({"goal":"Inspect page","tab":"product-b","url":"https://store.example/other","fields":["price"]}),
        "recover",
    )]);
    let s = Setup::new("BROWSE-GIVEN-TAB")?
        .stub_cassette(c)
        .start()
        .await?;
    let reply =
        s.gw.patch("/settings", json!({"browser":{"browsing_agent":"auto"}}))
            .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    let (host, _) = host::start(&s).await?;
    // The conversation already has the tab, as one the user just acted in.
    let admin = AdminClient::new(s.gw.clone(), s.agent.launch.admin_credential().unwrap());
    let opened = admin
        .send(
            reqwest::Method::POST,
            "/internal/browser/calls",
            Some(json!({"op":"tab.open","session":"general","args":{"url":"https://store.example/product-b"}})),
            &[],
        )
        .await?;
    assert_eq!(opened.status, 200, "{}", opened.text);
    let (_, turn) = s.turn("general", "Recover page task").await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    let requests = s.provider()?.requests();
    let result = outputs(requests.last().unwrap()).pop().unwrap().0["output"].clone();
    assert_eq!(result["status"], "done", "{result}");
    // Any open would have made the opened page the task's tab.
    assert_eq!(result["tab"], "product-b", "{result}");
    let second = requests.iter().filter(|r| executor(r)).nth(1).unwrap();
    let text = second["input"][0]["content"][0]["text"].as_str().unwrap();
    let scope: Value = serde_json::from_str(text.split_once("Current scope:\n").unwrap().1)?;
    assert_eq!(scope["open"], "unavailable");
    assert!(scope["action_log"].to_string().contains("not_opened"));
    host.abort();
    let _ = host.await;
    s.finish().await
}
