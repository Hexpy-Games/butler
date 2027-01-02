use super::*;

const WORKER: &str = "role: worker";

fn worker(id: &str, action: &str, inputs: &Value) -> Value {
    call(
        id,
        "delegate_to_worker",
        &json!({
            "task":{"scope":{"paths":[format!("tasks/{action}")]},"inputs":inputs,
                "output":{"format":"text","fields":["summary"]}},
            "action_key":action,"objective":format!("Complete action {action}"),
            "acceptance_criteria":["Reported"],"implementation_brief":"Report findings","safe_title":"Research"
        }),
    )
}

#[tokio::test]
async fn the_mark_reaches_butler_through_a_steward() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server) = scripted("HANDED-NESTED-RESULT", Access::Auto).await?;
    let [plan, review] = plan(
        "workers",
        &json!([{"action_key":"report","description":"Report findings"}]),
    );
    rounds(&script, PROMPT, vec![delegate(PROMPT)]);
    rounds(
        &script,
        STEWARD,
        vec![
            plan,
            review,
            worker("worker", "report", &json!([])),
            call("wait", "wait_for_worker", &json!({})),
        ],
    );
    rounds(&script, WORKER, reader(search(), "Forms checked."));
    rounds(&script, "Steward result", vec![]);
    rounds(&script, RESULT, vec![read("outward", DATA)]);
    s.gw.say_turn(CHAT, PROMPT).await?;
    let turn = result_turn(&s, CHAT).await?;
    assert_eq!(web_card(&s, CHAT, DATA).await?, turn["id"]);
    approve(&s, CHAT, "deny", None).await?;
    s.finish().await?;
    server.abort();
    Ok(())
}

async fn worker_flow(repeated: bool) -> Result<(), HarnessError> {
    let s = setup("HANDED-WORKER", Access::Auto)?.start().await?;
    web_config(&s)?;
    s.provider()?.set_chat_responder(if repeated {
        |body| worker_response(body, true)
    } else {
        |body| worker_response(body, false)
    });
    s.gw.say_turn(CHAT, PROMPT).await?;
    web_card(&s, CHAT, DATA).await?;
    approve(&s, CHAT, "deny", None).await?;
    s.finish().await
}

fn worker_response(body: &Value, repeated: bool) -> Option<ResponseRecord> {
    let text = body["input"].to_string();
    if text.contains(WORKER) {
        let steps = if text.contains("(action act)") {
            let [plan, review] = plan("direct", &json!([{"action_key":"act","description":"Act"}]));
            vec![plan, review, read("outward", DATA)]
        } else {
            reader_steps(body)
        };
        return respond(body, steps);
    }
    if text.contains(RESULT) {
        return respond(body, vec![]);
    }
    if !text.contains(STEWARD) {
        return respond(body, vec![delegate(PROMPT)]);
    }
    let [plan, review] = plan(
        "workers",
        &json!([
            {"action_key":"report","description":"Report"},{"action_key":"act","description":"Act"}
        ]),
    );
    let mut steps = vec![plan, review, worker("worker", "report", &json!([]))];
    if repeated {
        for n in 0..60 {
            let again = format!("again-{n}");
            steps.push(worker(&again, "report", &json!([])));
            if output(body, &again)
                .is_some_and(|out| out["output"]["error"]["code"] == "delegation_already_finished")
            {
                steps.push(read("outward", DATA));
                break;
            }
            steps.push(call(
                &format!("look-{n}"),
                "list_conversation_sessions",
                &json!({"limit":n+1}),
            ));
        }
    } else {
        let task = output(body, "worker").unwrap_or_default()["output"]["task_id"].clone();
        steps.push(worker(
            "second",
            "act",
            &json!([{"task":task,"use":"facts"}]),
        ));
        steps.push(call("wait", "wait_for_worker", &json!({})));
    }
    respond(body, steps)
}

#[tokio::test]
async fn a_repeated_request_returns_a_marked_result() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    worker_flow(true).await
}

#[tokio::test]
async fn a_worker_handed_a_reading_siblings_summary_asks() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    worker_flow(false).await
}

#[tokio::test]
async fn a_steward_continuing_reading_work_asks() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server) = scripted("HANDED-PRIOR", Access::Auto).await?;
    let keep = "Run echo.";
    let command = |id, line| {
        call(
            id,
            "run_command",
            &json!({"command":line,"summary":"Run echo","state_effect":"mutation","sandbox":"none"}),
        )
    };
    rounds(&script, keep, vec![command("keep", "echo kept")]);
    let first = paused(&s, CHAT, keep).await?;
    approve(&s, CHAT, "allow", Some("conversation")).await?;
    delivered(&s, CHAT, &first).await?;
    rounds(&script, PROMPT, vec![delegate(PROMPT)]);
    rounds(&script, STEWARD, reader(search(), "Forms checked."));
    s.gw.say_turn(CHAT, PROMPT).await?;
    let turn = result_turn(&s, CHAT).await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    let prior = turn["execution_controls"]["subsession_result"]["relation_id"]
        .as_str()
        .unwrap();
    let prompt = "Continue the research.";
    let mut continuation = delegate(prompt);
    let mut args: Value = serde_json::from_str(continuation["arguments"].as_str().unwrap())?;
    args["previous_relation_id"] = prior.into();
    continuation["arguments"] = args.to_string().into();
    rounds(&script, prompt, vec![continuation]);
    let [plan, review] = plan(
        "direct",
        &json!([{"action_key":"report","description":"Report findings"}]),
    );
    rounds(
        &script,
        STEWARD,
        vec![
            plan,
            review,
            command("kept-more", "echo kept more"),
            read("outward", DATA),
        ],
    );
    s.gw.say_turn(CHAT, prompt).await?;
    web_card(&s, CHAT, DATA).await?;
    assert!(script.requests.lock().unwrap().iter().any(|request| {
        output(request, "kept-more").is_some_and(|result| result["output"]["ok"] == true)
    }));
    approve(&s, CHAT, "deny", None).await?;
    s.finish().await?;
    server.abort();
    Ok(())
}
