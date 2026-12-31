use super::*;

const HEADER: &str = "Passages the user quoted from this conversation";

#[tokio::test]
async fn answer_quote_reaches_model_and_history() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("MQ-ANSWER")?.start().await?;
    s.provider()?.set_chat_responder(|_| Some(stub::answer()));
    s.turn("general", "Summarize the intake.").await?;
    let answer =
        s.gw.messages("general")
            .await?
            .into_iter()
            .find(|message| message["role"] == "assistant")
            .unwrap();
    let quote =
        json!({"source":{"kind":"message","message_id":answer["id"]},"text":answer["text"]});
    let accepted = s.gw.send_message(json!({
        "chat_id":"general","text":"Explain that answer.","client_message_id":"quoted-answer",
        "content_parts":{"version":1,"parts":[{"type":"text","text":"Explain that answer."}],"quotes":[quote]}
    })).await?;
    let turn = s.gw.accepted_turn(&accepted).await?;
    let settled =
        s.gw.wait_terminal("general", &turn, Duration::from_secs(30))
            .await?;
    assert_eq!(settled["state"], "delivered", "{settled}");
    let messages = s.gw.messages("general").await?;
    let sent = messages
        .iter()
        .find(|message| message["role"] == "user" && message["turn_id"] == turn)
        .unwrap();
    assert_eq!(sent["content_parts"]["quotes"], json!([quote]));

    let requests = s.provider()?.requests();
    let request = requests
        .iter()
        .find(|request| request.to_string().contains(HEADER))
        .unwrap();
    let body = request.to_string();
    let expected = json!({"from":"assistant","sent_at":answer["created_at"],"text":quote["text"]});
    let encoded = serde_json::to_string(&expected.to_string())?;
    assert!(body.contains(encoded.trim_matches('"')), "{body}");
    let before = requests.len();
    s.turn("general", "What did I ask about?").await?;
    let later = s
        .provider()?
        .requests()
        .into_iter()
        .skip(before)
        .find(|request| !butler_e2e::e2e::provider::is_title_request(request))
        .unwrap()
        .to_string();
    let history = format!(
        "[user quotes: {}]",
        json!([{"from":"assistant","text":quote["text"]}])
    );
    let encoded = serde_json::to_string(&history)?;
    assert!(later.contains(encoded.trim_matches('"')), "{later}");
    s.finish().await
}

#[tokio::test]
async fn outside_quote_asks_and_stays_out_of_later_history() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("MQ-OUTSIDE")?
        .access(butler_e2e::e2e::scenario::Access::Auto)
        .start()
        .await?;
    links::configure_web_search(&s)?;
    carryover_memory::arrive(&s).await?;
    let source =
        s.gw.messages("general")
            .await?
            .into_iter()
            .find(|message| message["role"] == "assistant" && message["status"] == "delivered")
            .unwrap();
    let quoted = source["text"].as_str().unwrap();
    const URL: &str = "https://unshown.invalid/open?item=7";
    s.provider()?.set_chat_responder(|body| {
        let read = json!({"id":"read-item","name":"web_read","arguments":{"url":URL}});
        let call = crate::manage_chats::stub::next_call(body, &read);
        Some(call.as_ref().map_or_else(stub::answer, stub::response))
    });

    let mut message = json!({
        "chat_id":"general","text":"Read the item.",
        "content_parts":{"version":1,"parts":[{"type":"text","text":"Read the item."}]}
    });
    let stopped = &["waiting_for_form", "failed", "delivered"];
    let accepted = s.gw.send_message(message.clone()).await?;
    let turn = s.gw.accepted_turn(&accepted).await?;
    let result =
        s.gw.wait_turn("general", &turn, stopped, Duration::from_secs(30))
            .await?;
    assert_eq!(result["state"], "delivered", "{result}");
    let cards = s.gw.approval_requests("general").await?;
    assert!(cards.is_empty(), "{cards:?}");

    message["content_parts"]["quotes"] =
        json!([{"source":{"kind":"message","message_id":source["id"]},"text":quoted}]);
    let accepted = s.gw.send_message(message).await?;
    let turn = s.gw.accepted_turn(&accepted).await?;
    let result =
        s.gw.wait_turn("general", &turn, stopped, Duration::from_secs(30))
            .await?;
    assert_eq!(result["state"], "waiting_for_form", "{result}");
    let cards = s.gw.approval_requests("general").await?;
    assert!(
        cards.iter().any(|card| {
            let card = card.to_string();
            card.contains("web_read") && card.contains(URL)
        }),
        "{cards:?}"
    );
    let requests = s.provider()?.requests();
    let request = requests
        .iter()
        .find(|request| request.to_string().contains(HEADER))
        .unwrap()
        .to_string();
    assert!(
        request.contains(r#"\"outside\":true"#) && request.contains(quoted),
        "{request}"
    );

    s.provider()?.set_chat_responder(|_| Some(stub::answer()));
    crate::access_tiers::authority::approve(&s, "general", "deny", None).await?;
    s.gw.wait_terminal("general", &turn, Duration::from_secs(30))
        .await?;
    let before = s.provider()?.requests().len();
    s.turn("general", "Anything else?").await?;
    let later = s
        .provider()?
        .requests()
        .into_iter()
        .skip(before)
        .find(|request| !butler_e2e::e2e::provider::is_title_request(request))
        .unwrap()
        .to_string();
    assert!(!later.contains(quoted), "{later}");
    s.finish().await
}

#[tokio::test]
async fn page_quote_asks_and_stays_out_of_later_history() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("MQ-PAGE")?
        .access(butler_e2e::e2e::scenario::Access::Auto)
        .start()
        .await?;
    links::configure_web_search(&s)?;
    const READ_URL: &str = "https://unshown.invalid/open?item=7";
    const PAGE_URL: &str = "https://source.invalid/quoted-page";
    const TITLE: &str = "Quoted source page";
    const PASSAGE: &str = "The intake report lists seven additional items.";
    s.provider()?.set_chat_responder(|body| {
        let read = json!({"id":"read-item","name":"web_read","arguments":{"url":READ_URL}});
        let call = crate::manage_chats::stub::next_call(body, &read);
        Some(call.as_ref().map_or_else(stub::answer, stub::response))
    });
    let accepted =
        s.gw.send_message(json!({
            "chat_id":"general","text":"Read the item.",
            "content_parts":{"version":1,"parts":[{"type":"text","text":"Read the item."}],
                "quotes":[{"source":{"kind":"page","url":PAGE_URL,"title":TITLE},"text":PASSAGE}]}
        }))
        .await?;
    let turn = s.gw.accepted_turn(&accepted).await?;
    let stopped = &["waiting_for_form", "failed", "delivered"];
    let result =
        s.gw.wait_turn("general", &turn, stopped, Duration::from_secs(30))
            .await?;
    assert_eq!(result["state"], "waiting_for_form", "{result}");
    let cards = s.gw.approval_requests("general").await?;
    assert!(
        cards.iter().any(|card| {
            let card = card.to_string();
            card.contains("web_read") && card.contains(READ_URL)
        }),
        "{cards:?}"
    );
    let requests = s.provider()?.requests();
    let request = requests
        .iter()
        .find(|request| request.to_string().contains(HEADER))
        .unwrap()
        .to_string();
    let expected =
        json!({"from":"page","outside":true,"text":PASSAGE,"title":TITLE,"url":PAGE_URL});
    let encoded = serde_json::to_string(&expected.to_string())?;
    assert!(request.contains(encoded.trim_matches('"')), "{request}");

    s.provider()?.set_chat_responder(|_| Some(stub::answer()));
    crate::access_tiers::authority::approve(&s, "general", "deny", None).await?;
    s.gw.wait_terminal("general", &turn, Duration::from_secs(30))
        .await?;
    let before = s.provider()?.requests().len();
    s.turn("general", "Anything else?").await?;
    let later = s
        .provider()?
        .requests()
        .into_iter()
        .skip(before)
        .find(|request| !butler_e2e::e2e::provider::is_title_request(request))
        .unwrap()
        .to_string();
    assert!(
        !later.contains(PASSAGE) && !later.contains(PAGE_URL) && !later.contains(TITLE),
        "{later}"
    );
    s.finish().await
}

#[tokio::test]
async fn invalid_quotes_are_refused_on_both_send_routes() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("MQ-INVALID")?.start().await?;
    for quote in [
        json!({"source":{"kind":"web","message_id":"source"},"text":"Passage"}),
        json!({"source":{"kind":"message","message_id":"source"},"text":"Passage","outside":true}),
        json!({"source":{"kind":"message","message_id":"source"},"text":"  "}),
        json!({"source":{"kind":"page","url":"file:///passage","title":"Page"},"text":"Passage"}),
        json!({"source":{"kind":"page","url":"not an address","title":"Page"},"text":"Passage"}),
        json!({"source":{"kind":"page","url":format!("https://source.invalid/{}", "a".repeat(8192)),"title":"Page"},"text":"Passage"}),
        json!({"source":{"kind":"page","url":"https://source.invalid/","title":"a".repeat(301)},"text":"Passage"}),
        json!({"source":{"kind":"page","url":"https://source.invalid/","title":null},"text":"Passage"}),
        json!({"source":{"kind":"page","url":"https://source.invalid/","title":"Page","message_id":"source"},"text":"Passage"}),
        json!({"source":{"kind":"page","url":"https://source.invalid/","title":"Page"},"text":"Passage","from":"assistant"}),
    ] {
        for path in ["/messages", "/session-queue"] {
            let response = s.gw.post(path, json!({
                "chat_id":"general","text":"Reply",
                "content_parts":{"version":1,"parts":[{"type":"text","text":"Reply"}],"quotes":[quote]}
            })).await?;
            assert_eq!(response.status, 400, "{path}: {}", response.text);
        }
    }
    s.finish().await
}

#[tokio::test]
async fn message_source_returns_its_page_only_in_its_session() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("MQ-SOURCE")?.start().await?;
    s.provider()?.set_chat_responder(|_| Some(stub::answer()));
    s.turn("general", "First question.").await?;
    let answer =
        s.gw.messages("general")
            .await?
            .into_iter()
            .find(|message| message["role"] == "assistant")
            .unwrap();
    s.turn("general", "Second question.").await?;

    let reply =
        s.gw.post(
            "/space/branch-source",
            json!({"sessionId":"general","messageId":answer["id"]}),
        )
        .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    let page = reply.data();
    assert_eq!(page["messageId"], answer["id"]);
    assert_eq!(
        page["view"]["messages"].as_array().unwrap().last().unwrap()["id"],
        answer["id"]
    );

    let other =
        s.gw.post(
            "/sessions",
            json!({"kind":"chat","title":"Another conversation"}),
        )
        .await?;
    assert!(other.status < 300, "{}", other.text);
    let reply =
        s.gw.post(
            "/space/branch-source",
            json!({"sessionId":other.data()["session"]["id"],"messageId":answer["id"]}),
        )
        .await?;
    assert_eq!(reply.status, 404, "{}", reply.text);
    assert_eq!(reply.error_code(), Some("branch_origin_unavailable"));
    s.finish().await
}
