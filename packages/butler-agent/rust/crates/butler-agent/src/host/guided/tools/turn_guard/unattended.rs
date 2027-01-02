//! Feedback for scheduled tool calls.

use butler_core::json::JsonDocument;
use butler_turn::btcc::ToolExecutionError;
use serde_json::{Value, json};

use super::GuidedTools;

/// What a grant for `capability` would cover, for the run report.
fn grant_kind(capability: &str) -> &'static str {
    match capability {
        // A remote observation is a contained writing command; network is open.
        "run_command" | "run_command_remote_observation" => "command",
        "call_mcp_tool" => "connector",
        "web_search" | "web_read" | "browser_read" => "web_request",
        "write_file" | "edit_file" => "file_edit",
        "read_file" | "list_files" | "grep_files" => "file_read",
        "create_automation" | "update_automation" | "delete_automation" | "run_due_automations" => {
            "schedule"
        }
        "set_wallpaper" | "save_wallpaper_module" => "settings",
        "start_topic_conversation" | "manage_conversation_sessions" => "conversation",
        name if name.starts_with("browser_") => "browser",
        _ => "other",
    }
}

/// D8: the result an unattended run gets instead of an approval it cannot
/// receive. No authority request exists; the run reports the skipped step.
pub(in crate::host::guided::tools) fn unattended_result(
    permission_applies: bool,
    capability: &str,
    subject: &str,
) -> Result<JsonDocument, ToolExecutionError> {
    let value = unattended_feedback(permission_applies, capability, subject);
    JsonDocument::from_value(&value).map_err(super::super::effect::wire_error)
}

pub(in crate::host::guided::tools) fn unattended_feedback(
    permission_applies: bool,
    capability: &str,
    subject: &str,
) -> Value {
    let reason = if permission_applies {
        "No saved permission covers this step."
    } else {
        "Saved permissions do not apply to this step."
    };
    let required_grant =
        permission_applies.then(|| json!({"kind":grant_kind(capability),"subject":subject}));
    json!({"ok":false,"error":{
        "reason":reason,
        "code":"schedule_permission_required",
        "message":"This run cannot ask for permission, so this step did not run.",
        "recoverable":true,
        "required_grant":required_grant,
        "next_action":super::super::feedback::repair("schedule_permission_required"),
    }})
}

/// D8 for questions: an unattended run cannot wait for an answer either.
pub(in crate::host::guided::tools) fn unattended_question() -> Value {
    json!({"ok":false,"error":{
        "code":"schedule_question_unavailable",
        "message":"This scheduled run cannot ask the user.",
        "recoverable":true,
        "next_action":super::super::feedback::repair("schedule_question_unavailable"),
    }})
}

/// A denied scheduled action needs a different mode, rather than a waiting review.
pub(in crate::host::guided::tools) async fn unattended_denial(
    owner: &GuidedTools,
    call: &butler_turn::btcc::ModelRoundToolCall,
) -> Result<JsonDocument, ToolExecutionError> {
    super::super::attention::skipped_call(owner, call).await;
    let subject = call
        .arguments
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or(&call.name);
    unattended_result(false, &call.name, subject)
}

/// The same fail-fast response and run attention for scheduled and Run now turns.
pub(in crate::host::guided::tools) async fn schedule_browser_feedback(
    owner: &GuidedTools,
    call: &butler_turn::btcc::ModelRoundToolCall,
    input: &Value,
    target: &str,
    code: &str,
) -> Option<Value> {
    let message = match code {
        "schedule_signin_off" => {
            "This schedule's Use sign-in info option (로그인 정보 사용) is off, so this run cannot use signed-in sites."
        }
        "schedule_payment_off" => {
            "This schedule's Use payment info option (결제 정보 사용) is off, so this run cannot pay."
        }
        _ => return None,
    };
    super::super::attention::skipped_input(owner, call, input.clone(), target, code).await;
    Some(
        json!({"ok":false,"status":"not_dispatched","reason":code,"error":{
            "code":code,"message":message,"recoverable":true,"next_action":super::super::feedback::repair(code)
        }}),
    )
}
