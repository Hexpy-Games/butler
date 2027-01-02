use super::*;

fn failed_reply(request: &Value) -> Option<ResponseRecord> {
    if prompt(request).is_some() {
        Some(title_response("The model did not produce a briefing."))
    } else {
        reply(request)
    }
}

/// A time zone suggests the city it is named after, under old zone names too,
/// and suggesting one chooses nothing.
async fn zones_suggest_places(s: &Scenario) -> Result<(), HarnessError> {
    for (zone, suggestion) in [
        ("Asia/Seoul", Some(("Seoul", "KR"))),
        ("Asia/Calcutta", Some(("Kolkata", "IN"))),
        ("Etc/UTC", None),
    ] {
        let reply = s.gw.get(&format!("/places?zone={zone}")).await?;
        expect_status(&reply, 200, "suggest a place")?;
        let places = reply.data()["places"].as_array().unwrap();
        assert_eq!(places.len(), usize::from(suggestion.is_some()), "{zone}");
        if let Some(expected) = suggestion {
            let id = places[0]["id"].as_str().unwrap();
            let found = butler_runtime::almanac::find(id)?.unwrap();
            assert_eq!((found.en.name.as_str(), found.country.as_str()), expected);
        }
    }
    assert_eq!(s.gw.settings().await?["briefing_place"], Value::Null);
    Ok(())
}

async fn wait_for_requests(s: &Scenario, count: usize) -> Result<(), HarnessError> {
    tokio::time::timeout(WAIT, async {
        while requests(s)?.len() < count {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        Ok(())
    })
    .await
    .map_err(|_| HarnessError(format!("expected {count} briefing requests")))?
}

fn forecast(days: &[&str]) -> Value {
    let samples: Vec<_> = days
        .iter()
        .flat_map(|day| {
            [("08", 4), ("12", 13)].map(|(hour, temperature)| {
                json!({"time":format!("{day}T{hour}:00:00Z"),"data":{
                    "instant":{"details":{"air_temperature":temperature}},
                    "next_6_hours":{"summary":{"symbol_code":"clearsky"}}
                }})
            })
        })
        .collect();
    json!({"properties":{"timeseries":samples}})
}

#[tokio::test]
async fn briefing_retries_and_carries_over() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let weather = Arc::<Weather>::default();
    *weather.forecast.lock().unwrap() = Some(forecast(&["2026-10-05", "2026-10-06"]));
    let place = butler_runtime::almanac::search("Seoul", 1)?.remove(0);
    let (mut s, address) = setup("BRIEFING-RETRY", START, json!({
        "timezone":"UTC","language":"ko","briefing_place":null,"briefing_times":["08:00","13:00","18:00","20:00"]
    }), weather.clone(), false).await?;
    zones_suggest_places(&s).await?;
    let live = LiveEvents::subscribe(&s.gw, 0).await?;
    advance(&address, "2026-10-05T07:15:00.000Z").await?;
    let morning_chat = chat(&s, "Morning review").await?;
    assert_eq!(
        turn_state(&s.turn(&morning_chat, "Record the morning work.").await?.1),
        "delivered"
    );
    s.provider()?.set_chat_responder(failed_reply);
    advance(&address, MORNING).await?;
    wait_for_requests(&s, 1).await?;
    assert_eq!(s.gw.messages("general").await?, [] as [Value; 0]);
    expect_status(
        &s.gw
            .patch("/settings", json!({"briefing_place":place.id}))
            .await?,
        200,
        "choose a place",
    )?;
    s.provider()?.set_chat_responder(reply);
    let retry = "2026-10-05T08:05:00.000Z";
    advance(&address, retry).await?;
    let first = report(&live, retry).await?;
    assert!(
        group(&first, "today")
            .iter()
            .any(|item| item["kind"] == "weather")
    );
    assert!(
        group(&first, "today")
            .iter()
            .any(|item| item["kind"] == "holiday")
    );
    assert_eq!(weather.requests.lock().unwrap().len(), 1);
    assert_eq!(requests(&s)?.len(), 2);

    let earlier = chat(&s, "Midday review").await?;
    advance(&address, "2026-10-05T12:00:00.000Z").await?;
    assert_eq!(
        turn_state(&s.turn(&earlier, "Record the midday work.").await?.1),
        "delivered"
    );
    s.provider()?.set_chat_responder(failed_reply);
    advance(&address, "2026-10-05T13:00:00.000Z").await?;
    wait_for_requests(&s, 3).await?;
    advance(&address, "2026-10-05T13:05:00.000Z").await?;
    wait_for_requests(&s, 4).await?;
    let later = chat(&s, "Evening review").await?;
    advance(&address, "2026-10-05T17:00:00.000Z").await?;
    wait_for_requests(&s, 5).await?;
    assert_eq!(
        turn_state(&s.turn(&later, "Record the evening work.").await?.1),
        "delivered"
    );
    expect_status(
        &s.gw.patch("/settings", json!({"language":"en"})).await?,
        200,
        "set English",
    )?;
    s.provider()?.set_chat_responder(reply);
    let evening = "2026-10-05T18:00:00.000Z";
    advance(&address, evening).await?;
    let sent = report(&live, evening).await?;
    let chats = group(&sent, "chats");
    assert_eq!(chats.len(), 2);
    assert!(
        chats
            .iter()
            .any(|item| item["ref"]["session_id"] == earlier)
    );
    assert!(chats.iter().any(|item| item["ref"]["session_id"] == later));
    assert_eq!(
        sent["answer_blocks"][0]["spec"]["blocks"][0]["groups"][0]["title"],
        "Conversations"
    );
    let calls = requests(&s)?;
    let last = calls.last().unwrap();
    assert!(
        last["instructions"]
            .as_str()
            .unwrap()
            .contains("Response language: en.")
    );
    assert_eq!(
        prompt(last).unwrap()["period"],
        json!({"from":"Oct 5, 8:05 AM","to":"Oct 5, 6 PM"})
    );
    assert_eq!(s.gw.messages("general").await?.len(), 2);

    expect_status(
        &s.gw
            .patch("/settings", json!({"briefing_enabled":false}))
            .await?,
        200,
        "turn off briefing",
    )?;
    advance(&address, "2026-10-05T19:00:00.000Z").await?;
    assert_eq!(
        turn_state(&s.turn(&later, "Record work with briefings off.").await?.1),
        "delivered"
    );
    let disabled_due = "2026-10-05T20:00:00.000Z";
    advance(&address, disabled_due).await?;
    s.agent.launch.set_env("BUTLER_E2E_APP_NOW", disabled_due);
    s.restart().await?;
    let live = LiveEvents::subscribe(&s.gw, 0).await?;
    assert_eq!(requests(&s)?.len(), calls.len());
    assert_eq!(s.gw.messages("general").await?.len(), 2);
    advance(&address, "2026-10-06T07:30:00.000Z").await?;
    expect_status(
        &s.gw
            .patch("/settings", json!({"briefing_enabled":true}))
            .await?,
        200,
        "enable the next briefing",
    )?;
    let due = "2026-10-06T08:00:00.000Z";
    advance(&address, "2026-10-06T07:59:00.000Z").await?;
    slot(&s, due, "sent", 1).await?;
    assert_eq!(s.gw.messages("general").await?.len(), 2);
    expect_status(
        &s.gw
            .patch("/settings", json!({"briefing_enabled":false}))
            .await?,
        200,
        "withdraw the prepared briefing",
    )?;
    expect_status(
        &s.gw
            .patch("/settings", json!({"briefing_enabled":true}))
            .await?,
        200,
        "enable the briefing again before it is due",
    )?;
    advance(&address, due).await?;
    assert_eq!(report(&live, due).await?["created_at"], due);
    assert_eq!(s.gw.messages("general").await?.len(), 3);
    s.finish().await
}

#[tokio::test]
async fn briefing_today() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let weather = Arc::<Weather>::default();
    *weather.forecast.lock().unwrap() = Some(forecast(&[
        "2026-12-29",
        "2026-12-30",
        "2026-12-31",
        "2027-01-01",
    ]));
    let place = butler_runtime::almanac::search("Seoul", 1)?.remove(0);
    let (s, address) = setup(
        "BRIEFING-TODAY",
        "2026-12-28T06:00:00.000Z",
        json!({
            "timezone":"UTC","language":"en","briefing_enabled":false,"briefing_place":place.id
        }),
        weather.clone(),
        true,
    )
    .await?;
    let live = LiveEvents::subscribe(&s.gw, 0).await?;
    let chat = chat(&s, "Personal dates").await?;
    let (_, turn) = s
        .turn(&chat, "The workshop anniversary is January 1 every year.")
        .await?;
    assert_eq!(turn_state(&turn), "delivered");
    crate::memory_fixture::settle(&s.sandbox.data).await?;
    let source =
        s.gw.messages(&chat)
            .await?
            .into_iter()
            .find(|m| m["role"] == "user")
            .unwrap();
    std::fs::create_dir_all(s.sandbox.data.join("personas"))?;
    let persona = "Use a measured, factual tone.";
    std::fs::write(s.sandbox.data.join("personas/active.md"), persona)?;
    advance(&address, "2026-12-28T09:00:00.000Z").await?;
    expect_status(
        &s.gw
            .patch("/settings", json!({"briefing_enabled":true}))
            .await?,
        200,
        "enable briefing",
    )?;

    let mut openings = Vec::new();
    for due in [
        "2026-12-29T08:00:00.000Z",
        "2026-12-30T08:00:00.000Z",
        "2026-12-31T08:00:00.000Z",
    ] {
        advance(&address, due).await?;
        let sent = report(&live, due).await?;
        openings.insert(
            0,
            sent["answer_blocks"][0]["spec"]["blocks"][0]["summary"].clone(),
        );
    }

    let holiday = "2027-01-01T08:00:00.000Z";
    advance(&address, holiday).await?;
    let sent = report(&live, holiday).await?;
    let items = group(&sent, "today");
    assert_eq!(
        items
            .iter()
            .map(|item| item["kind"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["holiday", "special_day", "weather"]
    );
    assert_eq!(items[0]["title"], "New Year's Day");
    assert_eq!(items[0]["state"], "Holiday");
    assert_eq!(items[1]["title"], "Special day");
    assert_eq!(items[1]["text"], "Workshop anniversary");
    assert_eq!(
        items[1]["ref"],
        json!({"session_id":chat,"message_id":source["id"]})
    );
    assert_eq!(items[2]["title"], "Clear");
    assert_eq!(items[2]["condition"], "clear");
    assert_eq!(items[2]["state"], "4° / 13°");
    assert_eq!(items[2]["text"], place.en.name);
    let health = s.gw.get("/health").await?;
    let version = health.data()["agent_version"].as_str().unwrap();
    {
        let recorded = weather.requests.lock().unwrap();
        assert_eq!(recorded.len(), 4);
        let (query, agent) = &recorded[3];
        assert_eq!(agent, &format!("Butler/{version} https://butler-agent.com"));
        assert_eq!(query, &format!("lat={:.2}&lon={:.2}", place.lat, place.lon));
    }
    let calls = requests(&s)?;
    let last = calls.last().unwrap();
    assert!(
        last["instructions"]
            .as_str()
            .unwrap()
            .contains("follow it instead of this tone")
    );
    let model_prompt = prompt(last).unwrap();
    assert_eq!(model_prompt["persona"], persona);
    assert_eq!(data(&model_prompt)["recent_openings"], json!(openings));
    assert_eq!(group(&sent, "chats"), [] as [Value; 0]);

    *weather.forecast.lock().unwrap() = None;
    advance(&address, "2027-01-02T07:30:00.000Z").await?;
    assert_eq!(
        turn_state(&s.turn(&chat, "Prepare the next workshop.").await?.1),
        "delivered"
    );
    let next_day = "2027-01-02T08:00:00.000Z";
    advance(&address, next_day).await?;
    let sent = report(&live, next_day).await?;
    assert_eq!(sent["created_at"], next_day);
    assert_eq!(group(&sent, "chats")[0]["ref"]["session_id"], chat);
    assert!(
        group(&sent, "today")
            .iter()
            .all(|item| item["kind"] != "weather")
    );
    assert_eq!(weather.requests.lock().unwrap().len(), 5);
    s.finish().await
}
