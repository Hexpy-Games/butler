//! Script selection lives entirely in the deterministic provider.
#![allow(dead_code, reason = "shared by several E2E test binaries")]
use axum::{Json, Router, extract::State, routing::post};
use butler_e2e::e2e::HarnessError;
use serde_json::{Value, json};
use std::{
    fmt::Write,
    sync::{Arc, Mutex},
};

#[derive(Default)]
pub(super) struct Script {
    pub prompt: Mutex<String>,
    pub steps: Mutex<std::collections::VecDeque<Value>>,
    pub requests: Mutex<Vec<Value>>,
}
pub(super) async fn start()
-> Result<(String, Arc<Script>, tokio::task::JoinHandle<()>), HarnessError> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    let script = Arc::new(Script::default());
    let router = Router::new()
        .route("/v1/responses", post(reply))
        .route_layer(axum::middleware::from_fn(
            butler_e2e::e2e::chatgpt_wire::validate,
        ))
        .with_state(script.clone());
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    Ok((url, script, server))
}
pub(super) fn call(name: &str, args: impl serde::Serialize) -> Value {
    let id = butler_e2e::e2e::nonce();
    let args = serde_json::to_value(args).unwrap();
    json!({"type":"function_call","id":id,"call_id":id,"name":name,"arguments":args.to_string(),"status":"completed"})
}
pub(super) fn done() -> Value {
    json!({"type":"message","id":"answer","role":"assistant","status":"completed","content":[{"type":"output_text","text":"Done.","annotations":[]}]})
}
/// Tool outputs of the newest request that carries any, unwrapped as the model reads
/// them. Background model calls (chat grouping, memory extraction) reach the stub too
/// and may arrive after the turn's last request.
pub(super) fn tool_outputs(script: &Script) -> Vec<Value> {
    let requests = script.requests.lock().unwrap();
    requests
        .iter()
        .rev()
        .filter_map(|request| request["input"].as_array())
        .map(|input| {
            input
                .iter()
                .filter(|item| item["type"] == "function_call_output")
                .map(|item| {
                    let output: Value =
                        serde_json::from_str(item["output"].as_str().unwrap()).unwrap();
                    output.get("output").cloned().unwrap_or(output)
                })
                .collect::<Vec<_>>()
        })
        .find(|outputs| !outputs.is_empty())
        .unwrap_or_default()
}
async fn reply(
    State(script): State<Arc<Script>>,
    Json(body): Json<Value>,
) -> impl axum::response::IntoResponse {
    let key = butler_e2e::e2e::matching::key("/v1/responses", &body, &Default::default());
    let selected = key.user_request == *script.prompt.lock().unwrap();
    script.requests.lock().unwrap().push(body.clone());
    let item = if selected {
        script
            .steps
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(done)
    } else {
        done()
    };
    if item["name"] == "deliver_files" {
        assert_delivery_schema(&body);
    }
    let mut events = vec![
        json!({"type":"response.created","response":{"id":"stub","status":"in_progress","output":[]}}),
        json!({"type":"response.output_item.added","output_index":0,"item":item}),
    ];
    if item["type"] == "function_call" {
        events.push(json!({"type":"response.function_call_arguments.delta","item_id":item["id"],"output_index":0,"delta":item["arguments"]}));
        events.push(json!({"type":"response.function_call_arguments.done","item_id":item["id"],"output_index":0,"arguments":item["arguments"]}));
    } else {
        events.push(json!({"type":"response.output_text.delta","item_id":item["id"],"output_index":0,"content_index":0,"delta":item["content"][0]["text"]}));
    }
    events.push(json!({"type":"response.output_item.done","output_index":0,"item":item}));
    events.push(json!({"type":"response.completed","response":{"id":"stub","object":"response","status":"completed","model":"gpt-6-luna","output":[item],"usage":{"input_tokens":100,"output_tokens":20,"total_tokens":120}}}));
    let wire = events
        .into_iter()
        .enumerate()
        .fold(String::new(), |mut wire, (n, mut event)| {
            event["sequence_number"] = json!(n);
            write!(
                wire,
                "event: {}\ndata: {event}\n\n",
                event["type"].as_str().unwrap()
            )
            .unwrap();
            wire
        });
    ([("content-type", "text/event-stream")], wire)
}

fn assert_delivery_schema(body: &Value) {
    use butler_runtime::capabilities::validate_native_arguments;
    let tool = butler_e2e::e2e::chatgpt_wire::functions(body)
        .find(|tool| tool["name"] == "deliver_files")
        .expect("deliver_files must be visible");
    let schema = &tool["parameters"];
    assert!(validate_native_arguments(&json!({"files":[{"path":"file"}]}), schema).is_ok());
    assert!(validate_native_arguments(&json!({"files":[]}), schema).is_err());
    assert!(
        validate_native_arguments(&json!({"files":vec![json!({"path":"file"});13]}), schema)
            .is_err()
    );
}

pub(crate) fn child(step: usize, work: &str) -> Value {
    match step {
        6 => write("scratch.txt", "Working notes"),
        7 => write("result.md", "Finished result"),
        8 => deliver("result.md", "Result"),
        9 => write("page.html", "<h1>Published</h1>"),
        10 => call("output_publish", json!({"path":"page.html","title":"Page"})),
        11 => call(
            "record_work_disposition",
            json!({"work_id":work,"disposition":"completed","summary":"Done","action_updates":[{"action_key":"compare","status":"done"}],"remaining_actions":[],"followups":[]}),
        ),
        _ => done(),
    }
}

pub(super) fn write(path: &str, text: &str) -> Value {
    call(
        "write_file",
        json!({"path":path,"content":text,"create_parents":true}),
    )
}
pub(super) fn deliver(path: &str, title: &str) -> Value {
    call(
        "deliver_files",
        json!({"files":[{"path":path,"title":title}]}),
    )
}
