//! Shared local-model scenario runner for agent-loop regressions.
use butler_e2e::e2e::{
    HarnessError,
    fake_servers::{ChatBehavior, FakeServer, LocalCapabilities},
};
use serde_json::Value;

pub(super) struct Run {
    pub(super) requests: Vec<Value>,
    pub(super) turn: Value,
    pub(super) reply: Option<Value>,
    /// Questions still open in the session view when the turn ended.
    pub(super) pending_questions: Value,
}

/// Runs one turn against a scripted local model; returns the tool-bearing
/// requests, the terminal turn and the delivered assistant message.
pub(super) async fn run(id: &str, script: Vec<Value>, prompt: &str) -> Result<Run, HarnessError> {
    let server = FakeServer::local_models(ChatBehavior {
        script,
        refuse_stream: true,
        local_capabilities: LocalCapabilities {
            ollama: Some(vec!["completion".into(), "tools".into()]),
            ..Default::default()
        },
        ..Default::default()
    })
    .await?;
    let s = crate::setup_local_models_support::with_local_server(id, &server).await?;
    crate::setup_local_models_support::use_local_model(&s, &server.base_url).await?;
    let (turn_id, turn) = s.turn("general", prompt).await?;
    let reply =
        s.gw.messages("general")
            .await?
            .into_iter()
            .find(|m| m["role"] == "assistant" && m["turn_id"] == turn_id);
    let requests = server
        .chat_requests()
        .into_iter()
        .filter(|r| r["stream"] != true && r["tools"].is_array())
        .collect();
    let view = s.gw.get("/session-view?session_id=general").await?;
    let pending_questions = view.data()["pending_questions"].clone();
    s.finish().await?;
    Ok(Run {
        requests,
        turn,
        reply,
        pending_questions,
    })
}
