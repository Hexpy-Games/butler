#![allow(dead_code, reason = "shared by several E2E test binaries")]
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use butler_e2e::e2e::{
    HarnessError,
    cassette::{Cassette, Chunk, Exchange, MatchKey, Meta, RequestRecord, ResponseRecord},
    scenario::Scenario,
};
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use std::fs;
use std::path::Path;
pub(super) const LIST: &str = "List files in this project.";
pub(super) const READ: &str = "Read the project marker.";
pub(super) const COMMAND: &str = "Run the project command, asking for approval.";
pub(super) const WRITE: &str = "Write written.txt in this project, asking for approval.";
pub(super) const DATA: &str = "Read the Butler data config with the file tool.";

pub(super) fn cassette(
    workspace: &Path,
    read: &Path,
    data: &Path,
) -> Result<Cassette, HarnessError> {
    let mut exchanges = Vec::new();
    for (index, (prompt, tool, args)) in [
        (LIST, "list_files", json!({"root":butler_platform::secure_fs::workspace_test_alias(workspace),"max_results":100})),
        (READ, "read_file", json!({"requests":[{"path":read,"max_bytes":2048}]})),
        (COMMAND, "run_command", json!({"command":"echo project-command > command.txt","cwd":butler_platform::secure_fs::workspace_test_alias(workspace),"state_effect":"mutation","summary":"Write command marker"})),
        (WRITE, "write_file", json!({"path":butler_platform::secure_fs::workspace_test_alias(&workspace.join("written.txt")),"content":"approved project write"})),
        (DATA, "read_file", json!({"requests":[{"path":butler_platform::secure_fs::workspace_test_alias(&data.join("butler.config.json")),"max_bytes":2048}]})),
    ].into_iter().enumerate() {
        let call = json!({"type":"function_call","id":format!("fc_{index}"),"call_id":format!("call_{index}"),"name":tool,"arguments":args.to_string(),"status":"completed"});
        let answer = json!({"type":"message","id":format!("msg_{index}"),"role":"assistant","status":"completed","content":[{"type":"output_text","text":"Project operation checked.","annotations":[]}]});
        let mut round = Vec::new();
        let effect = prompt == COMMAND || prompt == WRITE;
        let action = if prompt == COMMAND { "command" } else { "write" };
        if effect {
            for (step, name, arguments) in [
                (0, "start_work", json!({"objective":prompt})),
                (1, "replace_work_plan", json!({"objective":prompt,"execution_mode":"direct","actions":[{"action_key":action,"effect":{"capability":tool,"target":"project marker"}}],"checks":["Project marker contains the requested content"]})),
                (2, "record_work_review", json!({"subject":"plan","verdict":"accept","summary":"Only the approved project write","action_updates":[{"action_key":action,"status":"active"}]})),
            ] {
                let item = json!({"type":"function_call","id":format!("work_{step}"),"call_id":format!("work_{step}"),"name":name,"arguments":arguments.to_string(),"status":"completed"});
                exchanges.push(exchange(prompt, round.clone(), &item));
                round.extend(["function_call".into(),"function_call_output".into(),"user".into()]);
            }
        }
        exchanges.push(exchange(prompt, round.clone(), &call));
        round.extend(["function_call".into(),"function_call_output".into()]);
        if effect {
            let work = if prompt == COMMAND { "{{ECHO_1}}" } else { "{{ECHO_2}}" };
            let close = json!({"type":"function_call","id":format!("close_{index}"),"call_id":format!("close_{index}"),"name":"record_work_disposition","arguments":json!({"work_id":work,"disposition":"completed","summary":"Applied the approved project write","action_updates":[{"action_key":action,"status":"done"}]}).to_string(),"status":"completed"});
            exchanges.push(exchange(prompt, round.clone(), &close));
            round.extend(["function_call".into(),"function_call_output".into(),"user".into(),"user".into()]);
        }
        exchanges.push(exchange(prompt, round, &answer));
    }
    Ok(Cassette {
        scenario: "PROJECT-WORKSPACE".into(),
        meta: Meta {
            provider: "openai-subscription".into(),
            model: "openai/gpt-6-luna".into(),
            effort: Some("low".into()),
            ..Meta::default()
        },
        exchanges,
    })
}

fn exchange(prompt: &str, round: Vec<String>, item: &Value) -> Exchange {
    Exchange {
        request: RequestRecord {
            method: "POST".into(),
            path: "/v1/responses".into(),
            key: MatchKey {
                path: "/v1/responses".into(),
                model: "gpt-6-luna".into(),
                effort: Some("low".into()),
                user_request: prompt.into(),
                round,
            },
        },
        response: response(item),
    }
}

fn response(item: &Value) -> ResponseRecord {
    let completed = json!({"id":"resp_command","object":"response","status":"completed","model":"gpt-6-luna",
        "output":[item],"usage":{"input_tokens":100,"output_tokens":20,"total_tokens":120}});
    let mut events = vec![
        json!({"type":"response.created","response":{"id":"resp_command","status":"in_progress","output":[]}}),
        json!({"type":"response.output_item.added","output_index":0,"item":item}),
    ];
    if item["type"] == "function_call" {
        events.push(json!({"type":"response.function_call_arguments.delta","item_id":item["id"],"output_index":0,"delta":item["arguments"]}));
        events.push(json!({"type":"response.function_call_arguments.done","item_id":item["id"],"output_index":0,"arguments":item["arguments"]}));
    } else {
        events.push(json!({"type":"response.output_text.delta","item_id":item["id"],"output_index":0,"content_index":0,"delta":item["content"][0]["text"]}));
    }
    events.push(json!({"type":"response.output_item.done","output_index":0,"item":item}));
    events.push(json!({"type":"response.completed","response":completed}));
    ResponseRecord {
        status: 200,
        headers: vec![],
        chunks: events
            .into_iter()
            .enumerate()
            .map(|(i, mut event)| {
                event["sequence_number"] = json!(i);
                Chunk {
                    delay_ms: 0,
                    text: format!(
                        "event: {}\ndata: {event}\n\n",
                        event["type"].as_str().unwrap_or_default()
                    ),
                }
            })
            .collect(),
    }
}

pub(crate) type DefaultFolderRequests = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

pub(super) fn assert_default_folder(requests: &DefaultFolderRequests, folder: &Path, count: usize) {
    let expected = serde_json::to_string(&format!(
        "User's default project folder: {}. Projects live there;",
        folder.display()
    ))
    .unwrap();
    let requests = requests.lock().unwrap();
    assert_eq!(
        requests.len(),
        count,
        "every first turn must reach the stub"
    );
    for request in requests.iter() {
        assert!(
            request.contains(&expected[1..expected.len() - 1]),
            "unset setting must emit the effective home folder"
        );
    }
}

pub(crate) async fn default_folder_model()
-> Result<(String, tokio::task::JoinHandle<()>, DefaultFolderRequests), HarnessError> {
    use axum::{Router, routing::post};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}", listener.local_addr()?);
    let requests = DefaultFolderRequests::default();
    let app = Router::new()
        .route("/v1/responses", post(default_folder_reply))
        .route_layer(axum::middleware::from_fn(
            butler_e2e::e2e::chatgpt_wire::validate,
        ))
        .with_state(requests.clone());
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok((url, server, requests))
}

async fn default_folder_reply(
    axum::extract::State(requests): axum::extract::State<DefaultFolderRequests>,
    axum::Json(body): axum::Json<Value>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    use butler_e2e::e2e::{matching, sanitize::Placeholders};
    let key = matching::key("/v1/responses", &body, &Placeholders::default());
    if key.user_request == "Check the unset default folder." {
        requests.lock().unwrap().push(body.to_string());
    }
    let item = if key
        .user_request
        .starts_with("List my default project folder")
    {
        let input = body["input"].as_array().unwrap();
        let text = input
            .iter()
            .filter_map(|item| item["content"].as_array())
            .flatten()
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let folder = text
            .lines()
            .filter_map(|line| line.strip_prefix("User's default project folder: "))
            .next_back()
            .expect("default folder must be in the dynamic prompt")
            .split(". Projects live there;")
            .next()
            .unwrap();
        assert!(
            !body["instructions"]
                .as_str()
                .unwrap_or_default()
                .contains(folder),
            "folder leaked into cached prefix"
        );
        if key.round.is_empty() {
            json!({"type":"function_call","id":"fc_default","call_id":"call_default","name":"list_files","arguments":json!({"root":folder,"max_results":100}).to_string(),"status":"completed"})
        } else {
            json!({"type":"message","id":"msg_default","role":"assistant","status":"completed","content":[{"type":"output_text","text":"Folder checked.","annotations":[]}]})
        }
    } else {
        json!({"type":"message","id":"msg_unset","role":"assistant","status":"completed","content":[{"type":"output_text","text":"Ready.","annotations":[]}]})
    };
    (
        [("content-type", "text/event-stream")],
        response(&item)
            .chunks
            .into_iter()
            .map(|c| c.text)
            .collect::<String>(),
    )
        .into_response()
}

pub(crate) fn selection(s: &Scenario, path: &Path) -> Result<String, HarnessError> {
    let secret = fs::read_to_string(
        s.sandbox
            .data
            .join("state/app-gateway/project-folder-token-secret"),
    )?;
    let payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(
        &json!({"path":path,"expires_at":4_102_444_800_000_u64}),
    )?);
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.trim().as_bytes()).unwrap();
    mac.update(payload.as_bytes());
    Ok(format!(
        "v1.{payload}.{}",
        URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
    ))
}
pub(crate) async fn bind_project(s: &mut Scenario, folder: &Path) -> Result<String, HarnessError> {
    let token = selection(s, folder)?;
    s.patch_settings(
        json!({"default_project_folder_selection_token":token}),
        "project folder",
    )
    .await?;
    s.restart().await?;
    let created =
        s.gw.post(
            "/projects",
            json!({"source":"scratch","display_name":"작업 Project"}),
        )
        .await?;
    assert_eq!(created.status, 201, "{}", created.text);
    let project = created.data()["project"]["id"].as_str().unwrap();
    let reply = s.gw.post("/sessions", json!({"kind":"project","project_id":project,"workspace_mode":"local","title":"Workspace"})).await?;
    assert_eq!(reply.status, 201, "{}", reply.text);
    Ok(reply.data()["session"]["id"].as_str().unwrap().to_owned())
}
