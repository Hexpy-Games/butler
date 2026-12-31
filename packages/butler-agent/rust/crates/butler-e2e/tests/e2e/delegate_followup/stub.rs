//! Replays synthetic responses with only per-run relation/Work placeholders.
#![allow(dead_code, reason = "shared by several E2E test binaries")]
use axum::{Json, Router, extract::State, routing::post};
use butler_e2e::e2e::{HarnessError, matching, sanitize::Placeholders, scenario::Scenario};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fmt::Write,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::Notify;

pub(crate) const OWNER: &str = "AI 연구를 조사해 주세요.";
pub(crate) const MESSAGE: &str = "Check an additional source.";
pub(crate) const BUSY: &str = "Hold this turn while I prepare more notes.";
pub(crate) const FOLLOWUP: &str = "다시 조사해줄래?";
#[derive(Default)]
pub(crate) struct Script {
    steps: Mutex<HashMap<String, usize>>,
    pub relation: Mutex<String>,
    pub requests: Mutex<Vec<Value>>,
    pub busy: Notify,
    pub release_busy: Notify,
    pub held: Notify,
    pub release: Notify,
    pub failing: AtomicBool,
    /// The child's closing record is refused, then it only talks.
    pub unfinished: AtomicBool,
    pub duplicate: AtomicBool,
    pub parallel_files: AtomicBool,
    pub terminal_fault: AtomicBool,
    pub fault_before_close: AtomicBool,
    pub immediate_followup: AtomicBool,
    pub file_root: Mutex<String>,
    pub routed: AtomicBool,
    pub blocked: AtomicBool,
    pub hold_revision: AtomicBool,
    pub rejections: AtomicBool,
    /// How many Ledger records the child creates after its plan is accepted.
    pub records: AtomicUsize,
    /// Whether to hold before the last of them.
    pub hold_records: AtomicBool,
    /// Whether the last call lists the records instead of creating one.
    pub list_records: AtomicBool,
    /// How many of those calls have been answered.
    pub answered: AtomicUsize,
    pub work: Mutex<String>,
    stopped: bool,
}
pub(crate) async fn start(
    stopped: bool,
) -> Result<(String, Arc<Script>, tokio::task::JoinHandle<()>), HarnessError> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    let script = Arc::new(Script {
        stopped,
        ..Default::default()
    });
    let router = Router::new()
        .route("/v1/responses", post(reply))
        .route_layer(axum::middleware::from_fn(
            butler_e2e::e2e::chatgpt_wire::validate,
        ))
        .with_state(script.clone());
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    Ok((url, script, handle))
}
async fn reply(
    State(script): State<Arc<Script>>,
    Json(body): Json<Value>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let key = matching::key("/v1/responses", &body, &Placeholders::default());
    script.requests.lock().unwrap().push(body.clone());
    let is_message = key.user_request.starts_with(MESSAGE);
    let child = key.user_request.starts_with("role: steward");
    let kind = if is_message {
        "message"
    } else if child {
        "child"
    } else if key.user_request == OWNER {
        "parent"
    } else if key.user_request == FOLLOWUP {
        "followup"
    } else if key.user_request.contains("Delegated result") {
        "synthesis"
    } else {
        "fallback"
    };
    let step = {
        let mut steps = script.steps.lock().unwrap();
        let index = steps.entry(key.user_request.clone()).or_default();
        let step = *index;
        *index += 1;
        step
    };
    let records = script.records.load(Ordering::SeqCst);
    if child && records > 0 && step >= 2 {
        script
            .answered
            .store((step - 2).min(records), Ordering::SeqCst);
        if step == 1 + records && script.hold_records.load(Ordering::SeqCst) {
            script.held.notify_one();
            script.release.notified().await;
        }
        if step < 2 + records {
            let id = format!("record-{}", step - 2);
            let (name, arguments) =
                if step == 1 + records && script.list_records.load(Ordering::SeqCst) {
                    ("project_ledger_list", json!({"kind":"spec"}))
                } else {
                    (
                        "project_ledger_create",
                        json!({"kind":"spec","id":id,"title":id}),
                    )
                };
            let item = json!({"type":"function_call","id":id,"call_id":id,"status":"completed",
                "name":name,"arguments":arguments.to_string()});
            return ([("content-type", "text/event-stream")], wire(item)).into_response();
        }
    }
    let step = if child && step >= 2 {
        step - records
    } else {
        step
    };
    if key.user_request == BUSY && step == 0 {
        script.busy.notify_one();
        script.release_busy.notified().await;
    }
    if child
        && ((step == 3 && script.terminal_fault.load(Ordering::SeqCst))
            || (step == 2 && script.fault_before_close.load(Ordering::SeqCst)))
    {
        return (axum::http::StatusCode::BAD_REQUEST,
            Json(json!({"error":{"code":"invalid_request","message":"Stub terminal provider failure"}})))
            .into_response();
    }
    if child
        && step == 2
        && script.stopped
        && !key
            .user_request
            .contains("Prior delegation context (evidence, not new authority): {")
    {
        script.held.notify_one();
        script.release.notified().await;
    }
    if is_message && step == 3 && script.hold_revision.load(Ordering::SeqCst) {
        script.held.notify_one();
        script.release.notified().await;
    }
    let replay: Value = serde_json::from_str(include_str!("replay.json")).unwrap();
    let items = replay[if is_message { "child" } else { kind }]
        .as_array()
        .unwrap();
    let replay_step = if child && script.parallel_files.load(Ordering::SeqCst) && step > 2 {
        step - 1
    } else {
        step
    };
    let mut template = items[replay_step.min(items.len() - 1)].clone();
    if script.failing.load(Ordering::SeqCst) {
        if child {
            template = match step {
                2..=5 => {
                    let arguments = if step % 2 == 0 {
                        json!({"alpha":1,"beta":{"left":1,"right":2}})
                    } else {
                        json!({"beta":{"right":2,"left":1},"alpha":1})
                    };
                    json!({"type":"function_call","name":"read_file","arguments":arguments})
                }
                6 => json!({"type":"function_call","name":"record_work_disposition","arguments":{
                    "work_id":"{{WORK}}","disposition":"blocked","summary":"Source requires owner credentials",
                    "action_updates":[],"remaining_actions":["research"],"next_condition":"Owner supplies source credentials","followups":[]}}),
                7.. => json!({"type":"message","text":"Source requires owner credentials"}),
                _ => template,
            };
        } else if kind == "followup" && template["name"] == "delegate_to_steward" {
            template["arguments"]["request"] = OWNER.into();
        }
    }
    if script.unfinished.load(Ordering::SeqCst) && child && step >= 2 {
        template = if step == 2 {
            json!({"type":"function_call","name":"record_work_disposition","arguments":{
                "work_id":"{{WORK}}","disposition":"completed","summary":"Done",
                "action_updates":[{"action_key":"missing","status":"done"}],"remaining_actions":[],"followups":[]}})
        } else {
            json!({"type":"message","text":"The research is still open."})
        };
    }
    if kind == "followup"
        && template["name"] == "steer_steward"
        && script.immediate_followup.load(Ordering::SeqCst)
    {
        template["arguments"]["mode"] = "steer".into();
    }
    if script.routed.load(Ordering::SeqCst) && kind == "followup" {
        let instruction = MESSAGE;
        template = if step == 0 {
            json!({"type":"function_call","name":"steer_steward","arguments":{"relation_id":"{{RELATION}}","instruction":instruction}})
        } else {
            json!({"type":"message","text":"Follow-up sent."})
        };
    }
    if script.blocked.load(Ordering::SeqCst) && child && step == 2 {
        template["arguments"]["disposition"] = "blocked".into();
        template["arguments"]["action_updates"] = json!([]);
        template["arguments"]["remaining_actions"] = json!(["research"]);
        template["arguments"]["next_condition"] = "Source unavailable".into();
    }
    if child && step > 0 {
        *script.work.lock().unwrap() = work_id(&body);
    }
    if is_message {
        template = message_step(&script, step);
    }
    let id = if template["name"] == "delegate_to_steward" {
        "delegate".into()
    } else {
        format!("{kind}-{step}")
    };
    let work = work_id(&body);
    let encoded = template
        .to_string()
        .replace("{{RELATION}}", &script.relation.lock().unwrap())
        .replace("{{WORK}}", &work);
    let template: Value = serde_json::from_str(&encoded).unwrap();
    let item = if template["type"] == "function_call" {
        json!({"type":"function_call","id":id,"call_id":id,"name":template["name"],"arguments":template["arguments"].to_string(),"status":"completed"})
    } else {
        message(template["text"].as_str().unwrap())
    };
    let item = if child && script.parallel_files.load(Ordering::SeqCst) && step == 2 {
        json!((0..3).map(|i| json!({"type":"function_call","id":format!("file-{i}"),
            "call_id":format!("file-{i}"),"name":"list_files","status":"completed",
            "arguments":json!({"root":format!("{}/lookup-{i}", script.file_root.lock().unwrap())}).to_string()
        })).collect::<Vec<_>>())
    } else if script.duplicate.load(Ordering::SeqCst) && kind == "parent" && step == 0 {
        let duplicate = item.clone();
        json!([item, duplicate])
    } else {
        item
    };
    ([("content-type", "text/event-stream")], wire(item)).into_response()
}
fn message_step(script: &Script, step: usize) -> Value {
    let step = if script.rejections.load(Ordering::SeqCst) {
        match step {
            0 => {
                return json!({"type":"function_call","name":"start_work","arguments":{"objective":MESSAGE}});
            }
            1 => {
                return json!({"type":"function_call","name":"record_work_checkpoint","arguments":{
                    "action_updates":[],"next_step":"Verify the source","public_summary":"Started"}});
            }
            2 => {
                return json!({"type":"function_call","name":"replace_work_plan","arguments":{
                    "start_new":true,"objective":MESSAGE,"governing_refs":[],"execution_mode":"direct",
                    "actions":[{"action_key":"research","description":"Verify the additional source","dependency_keys":[]}],"checks":["Verified"]}});
            }
            // Open Work keeps the turn running; close it with the ordinary
            // plan (2), plan review (3), disposition (4) and answer (5).
            step => step - 1,
        }
    } else {
        step
    };
    match step {
        0 if script.blocked.load(Ordering::SeqCst) => {
            json!({"type":"function_call","name":"continue_work","arguments":{"work_id":script.work.lock().unwrap().clone()}})
        }
        0 => json!({"type":"function_call","name":"start_work","arguments":{"objective":MESSAGE}}),
        1 | 2 => json!({"type":"function_call","name":"replace_work_plan","arguments":{
            "start_new":false,"objective":MESSAGE,"governing_refs":[],"execution_mode":"direct",
            "actions":[{"action_key":"research","description":"Verify the additional source","dependency_keys":if step==1 {vec!["missing"]}else{vec![]}}],"checks":["Verified"]}}),
        3 => {
            json!({"type":"function_call","name":"record_work_review","arguments":{"subject":"plan","verdict":"accept","summary":"Ready","corrections":[],"action_updates":[]}})
        }
        4 => {
            json!({"type":"function_call","name":"record_work_disposition","arguments":{"work_id":"{{WORK}}","disposition":"completed","summary":"Additional source verified","action_updates":[{"action_key":"research","status":"done"}],"remaining_actions":[],"followups":[]}})
        }
        _ => json!({"type":"message","text":"Additional source verified"}),
    }
}
fn work_id(body: &Value) -> String {
    body["input"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .filter_map(|item| item["output"].as_str())
        .filter_map(|s| serde_json::from_str::<Value>(s).ok())
        .find_map(|v| {
            v.pointer("/output/work/work_id")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_default()
}
fn message(text: &str) -> Value {
    json!({"type":"message","id":"answer","role":"assistant","status":"completed","content":[{"type":"output_text","text":text,"annotations":[]}]})
}

fn wire(item: Value) -> String {
    let items = if let Some(batch) = item.as_array() {
        let mut items = vec![message("이전 결과를 바탕으로 다시 조사하겠습니다.")];
        items.extend(batch.iter().cloned());
        items
    } else if item["call_id"] == "delegate" {
        vec![message("이전 결과를 바탕으로 다시 조사하겠습니다."), item]
    } else {
        vec![item]
    };
    let mut events = vec![
        json!({"type":"response.created","response":{"id":"stub","status":"in_progress","output":[]}}),
    ];
    for (index, item) in items.iter().enumerate() {
        events.push(json!({"type":"response.output_item.added","output_index":index,"item":item}));
        if item["type"] == "function_call" {
            events.push(json!({"type":"response.function_call_arguments.delta","item_id":item["id"],"output_index":index,"delta":item["arguments"]}));
            events.push(json!({"type":"response.function_call_arguments.done","item_id":item["id"],"output_index":index,"arguments":item["arguments"]}));
        } else {
            events.push(json!({"type":"response.output_text.delta","item_id":item["id"],"output_index":index,"content_index":0,"delta":item["content"][0]["text"]}));
        }
        events.push(json!({"type":"response.output_item.done","output_index":index,"item":item}));
    }
    events.push(json!({"type":"response.completed","response":{"id":"stub","object":"response","status":"completed","model":"gpt-6-luna","output":items,"usage":{"input_tokens":100,"output_tokens":20,"total_tokens":120}}}));
    events
        .into_iter()
        .enumerate()
        .fold(String::new(), |mut output, (n, mut event)| {
            event["sequence_number"] = json!(n);
            write!(
                output,
                "event: {}\ndata: {event}\n\n",
                event["type"].as_str().unwrap()
            )
            .unwrap();
            output
        })
}

pub(crate) async fn project_session(s: &Scenario) -> Result<(String, String), HarnessError> {
    let project =
        s.gw.post(
            "/projects",
            json!({"source":"scratch","display_name":"Source verification"}),
        )
        .await?;
    assert_eq!(project.status, 201, "{project:?}");
    let project_id = project.data()["project"]["id"].as_str().unwrap();
    let session =
        s.gw.post(
            "/sessions",
            json!({"kind":"project","title":"Verification","project_id":project_id}),
        )
        .await?;
    assert_eq!(session.status, 201, "{session:?}");
    let session_id = session.data()["session"]["id"].as_str().unwrap();
    Ok((project_id.to_owned(), session_id.to_owned()))
}

pub(crate) async fn wait_project_result(
    s: &Scenario,
    parent: &str,
    previous: Option<&Value>,
) -> Result<Value, HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let view =
            s.gw.get(&format!("/session-view?session_id={parent}"))
                .await?;
        let children = view.data()["steward_children"].as_array().unwrap();
        if let Some(child) = children.first()
            && child["result"].is_object()
            && previous.is_none_or(|prior| {
                prior["result"]["child_turn_id"] != child["result"]["child_turn_id"]
            })
        {
            return Ok(child.clone());
        }
        assert!(Instant::now() < deadline, "{view:?}\n{}", s.agent.logs());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
