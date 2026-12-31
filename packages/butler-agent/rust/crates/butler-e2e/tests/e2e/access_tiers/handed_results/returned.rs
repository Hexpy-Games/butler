use super::*;
use butler_e2e::e2e::security::AdminClient;

/// A browser host whose opened page is no longer in any tab.
pub(super) async fn tabless_host(
    s: &Scenario,
    opened: &'static str,
) -> Result<tokio::task::JoinHandle<Result<(), HarnessError>>, HarnessError> {
    let admin = AdminClient::new(s.gw.clone(), s.agent.launch.admin_credential().unwrap());
    let mut stream = reqwest::Client::new()
        .get(format!("{}/internal/browser-host", s.gw.base))
        .bearer_auth(&s.gw.token)
        .header("x-butler-admin", &admin.admin)
        .send()
        .await?;
    assert_eq!(stream.status(), 200);
    Ok(tokio::spawn(async move {
        let mut buffer = String::new();
        while let Ok(frame) =
            crate::browser_delegation_support::next_frame(&mut stream, &mut buffer).await
        {
            let Some(id) = frame["id"].as_str() else {
                continue;
            };
            if frame["op"]
                .as_str()
                .is_some_and(|op| op.starts_with("use."))
            {
                continue;
            }
            let result = match frame["op"].as_str().unwrap() {
                "tab.open" => json!({"status":"ok","tab":"fixture","url":opened,
                    "title":"Form","epoch":1,"profile":"signed_out"}),
                "tabs.list" => json!({"status":"ok","tabs":[]}),
                _ => json!({"status":"refused","reason":"unsupported_op"}),
            };
            let reply = admin
                .send(
                    reqwest::Method::POST,
                    &format!("/internal/browser-host/results/{id}"),
                    Some(result),
                    &[],
                )
                .await?;
            assert_eq!(reply.status, 200, "{}", reply.text);
        }
        Ok::<(), HarnessError>(())
    }))
}

pub(super) fn assert_completed_reads(
    s: &Scenario,
    id: &str,
    child: Option<&str>,
) -> Result<(), HarnessError> {
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    assert!(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM btcc_guided_tool_calls WHERE turn_id=?1 AND tool_name='web_read'
         AND status='completed' AND json_extract(arguments_json,'$.url')=?2)",
        [id, DATA], |row| row.get::<_, bool>(0),
    )?);
    if let Some(child) = child {
        assert!(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM btcc_guided_tool_calls c JOIN btcc_turns t USING(turn_id)
             WHERE t.session_id=?1 AND c.tool_name='read_file' AND c.status='completed')",
            [child],
            |row| row.get::<_, bool>(0),
        )?);
    }
    Ok(())
}

#[tokio::test]
async fn a_returned_child_does_not_lend_addresses_from_an_earlier_child() -> Result<(), HarnessError>
{
    butler_e2e::gate!();
    const SECOND: &str = "Check other sources.";
    const REOPEN: &str = "Get the latest result and check the form.";
    let (s, script, server) = scripted("HANDED-RETURNED-CHILD", Access::Auto).await?;
    s.patch_settings(
        json!({"browser":{"browsing_agent":"off"}}),
        "direct browser tools",
    )
    .await?;
    let host = tabless_host(&s, DATA).await?;
    script
        .wait_for_tools
        .store(true, std::sync::atomic::Ordering::Relaxed);
    rounds(&script, PROMPT, vec![delegate(PROMPT)]);
    let open = call("open", "browser_open", &json!({"url":DATA}));
    rounds(&script, STEWARD, reader(open, "Form checked."));
    s.gw.say_turn(CHAT, PROMPT).await?;
    let first = result_turn(&s, CHAT).await?;
    assert_eq!(turn_state(&first), "delivered", "{first}");
    assert!(script.requests.lock().unwrap().iter().any(|body| {
        output(body, "open").is_some_and(|value| value["output"]["status"] == "ok")
    }));

    rounds(&script, SECOND, vec![delegate(SECOND)]);
    rounds(&script, STEWARD, reader(search(), "Other sources checked."));
    s.gw.say_turn(CHAT, SECOND).await?;
    let deadline = Instant::now() + Duration::from_secs(30);
    let relation = loop {
        if let Some(turn) = s.gw.turns(CHAT).await?.into_iter().find(|turn| {
            turn["id"] != first["id"]
                && turn_state(turn) == "delivered"
                && turn["execution_controls"]["subsession_result"].is_object()
        }) {
            break turn["execution_controls"]["subsession_result"]["relation_id"].clone();
        }
        assert!(
            Instant::now() < deadline,
            "no second result: {}",
            s.agent.logs()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let returned = call(
        "returned",
        "steer_steward",
        &json!({
            "relation_id":relation,"mode":"steer","instruction":REOPEN
        }),
    );
    rounds(&script, REOPEN, vec![returned, read("outward", DATA)]);
    let id = s.gw.say_turn(CHAT, REOPEN).await?;
    assert_eq!(web_card(&s, CHAT, DATA).await?, id);
    approve(&s, CHAT, "deny", None).await?;
    s.finish().await?;
    host.abort();
    server.abort();
    Ok(())
}
