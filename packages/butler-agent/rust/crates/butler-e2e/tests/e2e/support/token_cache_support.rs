//! Provider wire events and write/edit evidence assertions.
#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "E2E helpers shared by several test binaries; test assertions"
)]

use butler_e2e::e2e::HarnessError;
use serde_json::{Value, json};

pub(crate) fn assert_no_changed_files(value: &Value) {
    match value {
        Value::Object(fields) => {
            for (name, child) in fields {
                assert!(!matches!(
                    name.as_str(),
                    "changed_file" | "changed_files" | "changedFiles"
                ));
                assert_no_changed_files(child);
            }
        }
        Value::Array(items) => {
            for item in items {
                assert_no_changed_files(item);
            }
        }
        _ => {}
    }
}
pub(crate) fn wire(item: &Value) -> String {
    use std::fmt::Write;
    let items = item
        .as_array()
        .cloned()
        .unwrap_or_else(|| vec![item.clone()]);
    let mut events = vec![
        json!({"type":"response.created","response":{"id":"resp_1","status":"in_progress","output":[]}}),
    ];
    for (index, item) in items.iter().enumerate() {
        events.push(json!({"type":"response.output_item.added","output_index":index,"item":item}));
        if item["type"] == "function_call" {
            events.push(json!({"type":"response.function_call_arguments.delta","item_id":item["id"],"output_index":index,"delta":item["arguments"]}));
            events.push(json!({"type":"response.function_call_arguments.done","item_id":item["id"],"output_index":index,"arguments":item["arguments"]}));
        } else if item["type"] == "message" {
            events.push(json!({"type":"response.output_text.delta","item_id":item["id"],"output_index":index,"content_index":0,"delta":item["content"][0]["text"]}));
        }
        events.push(json!({"type":"response.output_item.done","output_index":index,"item":item}));
    }
    let mut usage = json!({"input_tokens":100,"output_tokens":20,"total_tokens":120});
    if item.is_array() {
        usage["input_tokens_details"] = json!({"cached_tokens":0});
    }
    events.push(json!({"type":"response.completed","response":{"id":"resp_1","object":"response","status":"completed","model":"gpt-6-sol","output":items,"usage":usage}}));
    let mut wire = String::new();
    for (index, mut event) in events.into_iter().enumerate() {
        event["sequence_number"] = json!(index);
        write!(
            wire,
            "event: {}\ndata: {event}\n\n",
            event["type"].as_str().unwrap()
        )
        .unwrap();
    }
    wire
}

pub(crate) async fn verify_write_edit(
    s: &butler_e2e::e2e::scenario::Scenario,
    requests: &[Value],
    rows: &[Value],
    turn_id: &str,
    marker: &str,
) -> Result<(), HarnessError> {
    for request in requests {
        assert_eq!(request["tools"], requests[0]["tools"]);
        for item in request["input"].as_array().unwrap() {
            if item["type"] == "function_call_output" {
                let output: Value = serde_json::from_str(item["output"].as_str().unwrap())?;
                assert_no_changed_files(&output);
            }
        }
    }
    for name in ["write_file", "edit_file"] {
        let row = rows
            .iter()
            .find(|row| row["safe_tool_name"] == name)
            .unwrap();
        let evidence = s.gw.operation_output(turn_id, row).await?;
        assert!(
            evidence.contains("changed_file"),
            "App evidence lost its diff"
        );
        assert!(
            evidence.contains(marker),
            "App evidence lost exact file text"
        );
    }
    Ok(())
}
