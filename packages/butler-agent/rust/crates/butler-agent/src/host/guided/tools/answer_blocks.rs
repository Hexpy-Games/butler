//! Atomic structured-answer acceptance; invalid specs stay model-private.
use super::{GuidedTools, dispatch::encoded};
use butler_runtime::capabilities::answer_blocks::{self, AnswerBlocksContext};
use butler_turn::btcc::{ModelRoundToolCall, ToolExecutionError};
use serde_json::{Value, json};

pub(super) async fn execute(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    call_id: &str,
    progress: &dyn butler_turn::btcc::AgentLoopProgress,
) -> Result<butler_core::json::JsonDocument, ToolExecutionError> {
    let result = execute_spec(owner, call, call_id).await;
    if let Ok(value) = &result {
        let outcome = if value.field("ok").ok().flatten() == Some("true") {
            "accepted"
        } else {
            "rejected"
        };
        // The draft is display only: a failed delivery never fails the call.
        if let Err(error) = progress
            .answer_blocks_draft(
                String::new(),
                0,
                Some(call.id.clone()),
                vec![json!({"op":"end", "outcome":outcome})],
            )
            .await
        {
            butler_core::diagnostic!("[answer-blocks] draft end failed code={}", error.code());
        }
    }
    result
}

async fn execute_spec(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    call_id: &str,
) -> Result<butler_core::json::JsonDocument, ToolExecutionError> {
    // A proposal is its reply text only.
    if owner.binding.plan_mode {
        return encoded(
            &json!({"ok":false,"error":{"code":"plan_mode_text_only","message":"Plan mode is on, so answer cards are not shown. Write this content, tables included, in the reply text."}}),
        );
    }
    let mut spec = Value::Object(call.arguments.clone());
    answer_blocks::normalize(&mut spec);
    let problems = validate_spec(owner, &spec).await?;
    if !problems.is_empty() {
        return encoded(
            &json!({"ok":false,"error":{"code":"invalid_blocks","message":"Correct the listed fields and resend the complete spec.","problems":problems}}),
        );
    }
    let shown = answer_blocks::shown(&spec);
    answer_blocks::accept(&mut owner.state.lock().answer_blocks, call_id, spec);
    encoded(&json!({"ok":true,"shown":shown}))
}

pub(super) async fn remember_source(
    owner: &GuidedTools,
    call_id: &str,
    source: &str,
) -> Result<(), ToolExecutionError> {
    if let Some(source) = answer_blocks::source_identity(source) {
        owner
            .journal
            .remember_read_source(
                owner.binding.turn_id.clone(),
                call_id.to_owned(),
                owner.binding.source_session_id.clone(),
                source,
            )
            .await
            .map_err(|e| ToolExecutionError::Integrity(e.into()))?;
    }
    Ok(())
}

pub(super) async fn remember_browser_source(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    call_id: &str,
    result: &Value,
) -> Result<(), ToolExecutionError> {
    if matches!(call.name.as_str(), "browser_open" | "browser_observe")
        && result["status"] == "ok"
        && let Some(source) = result["url"].as_str()
    {
        remember_source(owner, call_id, source).await?;
    }
    Ok(())
}

/// Shared turn evidence for answer blocks in replies and editable documents.
pub(super) async fn validate_spec(
    owner: &GuidedTools,
    spec: &Value,
) -> Result<Vec<answer_blocks::AnswerBlocksProblem>, ToolExecutionError> {
    let candidates = answer_blocks::sources(spec);
    let sources = owner
        .journal
        .read_sources(owner.binding.source_session_id.clone(), candidates)
        .await
        .map_err(|e| ToolExecutionError::Integrity(e.into()))?;
    let image_ids = answer_blocks::image_ids(spec);
    let images = super::browser::lookup_assets(owner, image_ids).await;
    let epics = lookup_epics(owner, answer_blocks::epic_ids(spec)).await;
    let context = AnswerBlocksContext {
        epic_project: &|id| epics.get(id).cloned(),
        now: chrono::Utc::now(),
        // Asset acceptance is owned by image_collect's store (T4).
        image_exists: &|id| images.contains(id),
        read_sources: &sources,
    };
    Ok(answer_blocks::validate_answer_blocks(spec, &context)
        .err()
        .unwrap_or_default())
}

/// App canon owns existence and active-project visibility for every referenced id.
/// Only real ids count: the App looks blocks up by them.
pub(super) async fn lookup_epics(
    owner: &GuidedTools,
    ids: Vec<String>,
) -> std::collections::HashMap<String, String> {
    let mut projects = std::collections::HashMap::new();
    for id in ids {
        let result =
            super::canon::request(owner, "read", json!({"arguments":{"view":"epic","id":id}}))
                .await;
        if result["ok"] == true
            && result["untrusted_content"]["id"].as_str() == Some(id.as_str())
            && let Some(project) = result["untrusted_content"]["project_id"].as_str()
        {
            projects.insert(id, project.to_owned());
        }
    }
    projects
}
