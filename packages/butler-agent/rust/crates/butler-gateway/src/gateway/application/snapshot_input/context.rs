//! Rebuilds the trusted context sent with a claimed App turn.
use serde_json::{Map, Value, json};

use super::{AccessMode, ClaimedNativeSnapshot, settings};

pub(super) fn rebuilt_context(
    snapshot: &ClaimedNativeSnapshot,
    session_references: Value,
    quotes: Vec<Value>,
    access: &AccessMode,
    folder: String,
) -> Map<String, Value> {
    let mut context = Map::new();
    context.insert("version".into(), Value::from(1));
    if let Some(origin) = &snapshot.message_origin {
        context.insert("messageOrigin".into(), origin.clone().into());
    }
    if let Some(started_by) = &snapshot.started_by {
        context.insert("startedBy".into(), started_by.clone());
    }
    if snapshot.app_posted {
        context.insert("appPosted".into(), true.into());
    }
    context.insert("defaultProjectFolder".into(), folder.into());
    if let Some(seed) = snapshot.branch_seed.clone() {
        context.insert("branchSeed".into(), seed);
    }
    if let Some(record) = &snapshot.imported_record {
        context.insert("importedRecord".into(), record.clone());
    }
    context.insert("projectSources".into(), snapshot.project_sources.clone());
    context.insert("outputStore".into(), snapshot.output_store.clone().into());
    if let Some(parts) = snapshot.content_parts.as_ref() {
        let mut content = json!(parts);
        if content.get("quotes").is_some() {
            content["quotes"] = Value::Array(quotes);
        }
        context.insert("contentParts".into(), content);
    }
    context.insert("sessionReferences".into(), session_references);
    context.insert(
        "projectReferences".into(),
        snapshot.project_references.clone(),
    );
    context.insert(
        "session".into(),
        json!({"id":snapshot.chat_id,"kind":if snapshot.session_kind=="project"{"project"}else{"chat"},
            "accessMode":settings::access_mode_name(access)}),
    );
    context.insert(
        "conversation".into(),
        json!({"chatId":snapshot.chat_id,"userMessageId":snapshot.message_id,
            "turnId":snapshot.turn_id,"turnAttempt":snapshot.turn_attempt}),
    );
    if let Some(project) = snapshot.project.as_ref() {
        let mut value = json!({"id":project.id,"workspacePath":project.workspace_path});
        if let Some(id) = project.ledger_project_id.as_ref() {
            value["ledgerProjectId"] = Value::String(id.clone());
        }
        context.insert("project".into(), value);
    }
    context.insert(
        "model".into(),
        json!({"requestedModelRef":snapshot.execution_controls.get("model_ref"),
            "reasoningEffort":snapshot.execution_controls.get("reasoning_effort")}),
    );
    if let Some(value) = snapshot.authority_request_ref.as_ref() {
        context.insert("authorityRequestRef".into(), value.clone().into());
        context.insert(
            "authorityClientMessageId".into(),
            snapshot.message_id.clone().into(),
        );
    }
    if let Some(value) = snapshot.accepted_proposal.as_ref() {
        context.insert("acceptedProposal".into(), value.clone());
    }
    context
}
