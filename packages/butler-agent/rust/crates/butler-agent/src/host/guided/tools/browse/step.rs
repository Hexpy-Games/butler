use super::*;

/// web_read's largest passage window; its character budget still bounds the read.
const READ_PASSAGES: u64 = 8;

pub(super) fn parse(text: &str) -> Result<(String, Value), &'static str> {
    let value: Value = first_object(text).ok_or("invalid_executor_json")?;
    let object = value.as_object().ok_or("invalid_executor_json")?;
    if object.len() != 2 {
        return Err("invalid_executor_response");
    }
    let notes = value["notes"].as_str().ok_or("invalid_executor_notes")?;
    let next = value["next"].as_object().ok_or("invalid_executor_next")?;
    if next.len() != 1
        || !next
            .keys()
            .all(|key| ["act", "open", "read", "done", "stuck", "approve"].contains(&key.as_str()))
    {
        return Err("invalid_executor_next");
    }
    let next_value = &value["next"];
    if !valid_next(next_value) {
        return Err("invalid_executor_next");
    }
    Ok((notes.into(), next_value.clone()))
}

fn first_object(text: &str) -> Option<Value> {
    text.char_indices()
        .filter(|(_, ch)| *ch == '{')
        .find_map(|(start, _)| {
            serde_json::Deserializer::from_str(&text[start..])
                .into_iter::<Value>()
                .next()?
                .ok()
        })
}

fn call(name: &str, args: &Value) -> ModelRoundToolCall {
    ModelRoundToolCall {
        id: uuid::Uuid::new_v4().to_string(),
        name: name.into(),
        raw_arguments: args.to_string(),
        arguments: args.as_object().cloned().unwrap_or_default(),
        origin: None,
    }
}

async fn browser_call(
    owner: &GuidedTools,
    invocation: &GuidedInvocation<'_>,
    occurrence: &str,
    name: &str,
    args: Value,
) -> Result<Value, ToolExecutionError> {
    let call = call(name, &args);
    let occurrence = format!("{occurrence}:{name}");
    // Nested dispatch includes both browser actions and page readers. Keep its
    // future on the heap so the actor's poll stack does not embed that state.
    Box::pin(super::journal::execute(
        owner,
        invocation,
        &call,
        &occurrence,
    ))
    .await
}

pub(super) async fn observe(
    owner: &GuidedTools,
    invocation: &GuidedInvocation<'_>,
    occurrence: &str,
    tab: &Value,
) -> Result<Value, ToolExecutionError> {
    browser_call(
        owner,
        invocation,
        occurrence,
        "browser_observe",
        json!({"tab":tab,"full":true,"look":"never"}),
    )
    .await
}

pub(super) async fn open(
    owner: &GuidedTools,
    invocation: &GuidedInvocation<'_>,
    occurrence: &str,
    run: &mut Run,
    url: &Value,
) -> Result<Value, ToolExecutionError> {
    let result = browser_call(
        owner,
        invocation,
        occurrence,
        "browser_open",
        json!({"url":url}),
    )
    .await?;
    run.note_dialog(&result);
    if result["status"] == "ok" {
        run.tab = result["tab"].clone();
        run.opened.push(run.tab.clone());
    }
    Ok(result)
}

/// A finished run keeps only the tab it returns; the other pages it opened close.
pub(super) async fn close_spent(
    owner: &GuidedTools,
    invocation: &GuidedInvocation<'_>,
    occurrence: &str,
    run: &Run,
) {
    for (i, tab) in run.opened.iter().enumerate() {
        // After a stop no further step starts.
        if tab != &run.tab && !invocation.cancellation.is_cancelled() {
            let _ = browser_call(
                owner,
                invocation,
                &format!("{occurrence}:close:{i}"),
                "browser_close",
                json!({"tab": tab}),
            )
            .await;
        }
    }
}

pub(super) async fn execute(
    owner: &GuidedTools,
    invocation: &GuidedInvocation<'_>,
    occurrence: &str,
    run: &mut Run,
    next: &Value,
) -> Result<Value, ToolExecutionError> {
    if let Some(opened) = next.get("open") {
        if run.given_tab {
            return Ok(
                json!({"status":"not_opened","url":opened["url"],"reason":"Stay in the given tab: reach other pages through its links and controls."}),
            );
        }
        if opened["url"].as_str().is_none() {
            return Ok(json!({"status":"invalid_url"}));
        }
        let result = open(owner, invocation, occurrence, run, &opened["url"]).await?;
        return if result["status"] == "ok" {
            let observed = observe(owner, invocation, occurrence, &run.tab).await?;
            if observed["status"] != "ok" {
                run.remember(observed.clone());
            }
            Ok(observed)
        } else if result["status"] == "needs_approval" && result["reason"] == "approval_required" {
            Ok(json!({"status":"not_opened","url":opened["url"],
                "reason":"Opening this URL needs the user's approval, which only the planner can ask for.",
                "recovery":"Continue with pages you can open, or finish with what you found."}))
        } else {
            Ok(result)
        };
    }
    if let Some(read) = next.get("read") {
        let args = json!({"tab":run.tab,"query":read["query"],"start_chunk":read["start_chunk"],"max_chunks":READ_PASSAGES});
        let call = call("web_read", &args);
        return Box::pin(super::journal::execute(
            owner, invocation, &call, occurrence,
        ))
        .await;
    }
    let steps = &next["act"]["steps"];
    if !valid_steps(steps, &run.view) {
        return Ok(
            json!({"status":"invalid_steps","reason":"Use only supported actions and refs in the current view.","recovery":"Write each step as {\"action\",\"ref\",\"value\"} with refs from the current view."}),
        );
    }
    let args = json!({"tab":run.tab,"observation":run.observation,"steps":steps,"observe":false});
    let result = browser_call(owner, invocation, occurrence, "browser_act", args).await?;
    run.note_dialog(&result);
    if result["status"] == "needs_approval" {
        return Ok(result);
    }
    let observed = observe(owner, invocation, occurrence, &run.tab).await?;
    if result["status"] == "ok" {
        Ok(observed)
    } else {
        run.remember(observed);
        Ok(result)
    }
}

pub(super) fn valid_steps(steps: &Value, view: &Value) -> bool {
    let Some(steps) = steps
        .as_array()
        .filter(|steps| !steps.is_empty() && steps.len() <= 10)
    else {
        return false;
    };
    let text = view["untrusted_content"]["text"].as_str().unwrap_or("");
    steps.iter().all(|step| {
        [
            "click", "fill", "select", "scroll", "press", "type", "wait", "back", "upload",
        ]
        .iter()
        .any(|action| step["action"] == *action)
            && step.get("point").is_none()
            && step.get("target_point").is_none()
            && step.get("ref").is_none_or(|reference| {
                reference
                    .as_str()
                    .is_some_and(|reference| text.contains(&format!("[{reference}]")))
            })
    })
}

fn valid_next(next: &Value) -> bool {
    if let Some(done) = next.get("done") {
        return done["summary"].is_string()
            && done["fields"].as_object().is_some_and(|fields| {
                fields
                    .values()
                    .all(|value| value.is_null() || value.is_string())
            })
            && done["evidence"].as_array().is_some_and(|items| {
                items
                    .iter()
                    .all(|item| item["field"].is_string() && item["quote"].is_string())
            });
    }
    if let Some(stuck) = next.get("stuck") {
        return stuck["reason"].is_string() && stuck["needs"].is_string();
    }
    if let Some(open) = next.get("open") {
        return open["url"].is_string();
    }
    if let Some(read) = next.get("read") {
        return read["query"].is_string() && read["start_chunk"].as_u64().is_some();
    }
    let action = next.get("act").or_else(|| next.get("approve"));
    action.is_some_and(|action| {
        action["steps"]
            .as_array()
            .is_some_and(|steps| !steps.is_empty() && steps.len() <= 10)
            && (next.get("approve").is_none() || action["action"].is_string())
    })
}
