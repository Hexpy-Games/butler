//! `background_command`: list, status, logs, input and stop of this
//! conversation's own background jobs. Acting on your own job is not a new effect.
use super::{GuidedTools, dispatch::encoded};
use butler_core::json::JsonDocument;
use butler_turn::btcc::{ModelRoundToolCall, ToolExecutionError};
use serde_json::{Value, json};

impl GuidedTools {
    /// The conversation a background job belongs to: the App conversation
    /// that owns this session's browser, or the session itself.
    pub(super) async fn job_session(&self) -> String {
        self.subsessions
            .browser_owner(&self.binding.source_session_id)
            .await
            .ok()
            .flatten()
            .unwrap_or_else(|| self.binding.source_session_id.clone())
    }
}

pub(super) async fn execute(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
) -> Result<JsonDocument, ToolExecutionError> {
    let jobs = owner.app_endpoint.background_commands();
    let session = owner.job_session().await;
    let args = &call.arguments;
    let id = args.get("job_id").and_then(Value::as_str).unwrap_or("");
    let result = match args.get("action").and_then(Value::as_str) {
        Some("list") => Ok(jobs.list(&session)),
        Some("status") => jobs.status(&session, id),
        Some("logs") => {
            let since = args.get("since").and_then(Value::as_u64).unwrap_or(0);
            jobs.logs(&session, id, since)
        }
        Some("input") => {
            let text = args.get("text").and_then(Value::as_str).unwrap_or("");
            jobs.input(&session, id, text).await
        }
        Some("stop") => jobs.stop(&session, id).await,
        _ => Err("invalid_action"),
    };
    encoded(&result.unwrap_or_else(|reason| json!({"status":"not_dispatched","reason":reason})))
}
