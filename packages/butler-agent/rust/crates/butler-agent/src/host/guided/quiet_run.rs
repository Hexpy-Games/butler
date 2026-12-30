//! The journal evidence that lets a scheduled run end without a reply.
use butler_core::{json::JsonDocument, tool_protocol::ToolName};
use butler_turn::btcc::{BtccError, ModelRoundToolCall, ToolExecutionError, ToolJournalCall};
use serde_json::{Value, json};

use super::tools::GuidedTools;

/// Calls that only look, shared with connector delivery projection.
pub(crate) const LOOKS: &[ToolName] = &[
    ToolName::ToolSearch,
    ToolName::ToolDescribe,
    ToolName::RecallMemory,
    ToolName::QueryMemory,
    ToolName::ReadConversationContext,
    ToolName::ReadConversationSession,
    ToolName::ListConversationSessions,
    ToolName::ListOperationResults,
    ToolName::ReadOperationResults,
    ToolName::ReadToolOutputArtifact,
    ToolName::ReadToolEvidenceArtifact,
    ToolName::ListFiles,
    ToolName::ReadFile,
    ToolName::GrepFiles,
    ToolName::DocumentRead,
    ToolName::ListAutomations,
    ToolName::ListTodoList,
    ToolName::ListWorkStreams,
    ToolName::GetWorkDashboard,
    ToolName::CanonRead,
    ToolName::ListSkills,
    ToolName::LoadSkill,
    ToolName::ReadSkillFile,
];

const WORK: &[ToolName] = &[
    ToolName::StartWork,
    ToolName::ContinueWork,
    ToolName::ReplaceWorkPlan,
    ToolName::RecordWorkCheckpoint,
    ToolName::RecordWorkReview,
    ToolName::RecordWorkDisposition,
];

pub(crate) fn shown(calls: &[ToolJournalCall]) -> Vec<&str> {
    let mut shown = Vec::new();
    for call in calls {
        let allowed = match ToolName::parse(&call.name) {
            Some(ToolName::EndQuietly | ToolName::ToolSearch | ToolName::ToolDescribe) => true,
            Some(ToolName::RunCommand) => {
                let args = &call.arguments;
                !call.failed
                    && matches!(
                        args.get("state_effect").and_then(Value::as_str),
                        Some("read_only" | "validation" | "remote_observation")
                    )
                    && args.get("background") != Some(&Value::Bool(true))
                    && args.get("sandbox").and_then(Value::as_str) != Some("none")
                    && args
                        .get("output_paths")
                        .is_none_or(|paths| paths.as_array().is_some_and(Vec::is_empty))
            }
            Some(name) => {
                !call.failed
                    && (LOOKS.contains(&name)
                        || WORK.contains(&name)
                        || matches!(name, ToolName::WebSearch | ToolName::WebRead))
            }
            None => false,
        };
        if !allowed && !shown.contains(&call.name.as_str()) {
            shown.push(call.name.as_str());
        }
    }
    shown
}

fn is_work(name: &str) -> bool {
    ToolName::parse(name).is_some_and(|name| WORK.contains(&name))
}

/// Only a last end_quietly counts: a call after it may have found something to report.
pub(crate) fn is_quiet(calls: &[ToolJournalCall]) -> bool {
    shown(calls).is_empty()
        && calls
            .iter()
            .rfind(|call| !is_work(&call.name))
            .is_some_and(|call| call.name == ToolName::EndQuietly && !call.failed)
        && calls
            .iter()
            .rfind(|call| is_work(&call.name))
            .is_none_or(|call| {
                call.name == ToolName::RecordWorkDisposition
                    && call.arguments["disposition"] == "completed"
            })
}

pub(super) async fn execute(
    owner: &GuidedTools,
    earlier: &[ModelRoundToolCall],
) -> Result<JsonDocument, ToolExecutionError> {
    let result = if owner
        .current_run()
        .is_some_and(|run| run.scheduler_started())
    {
        let calls = owner
            .journal
            .turn_calls(owner.binding.turn_id.clone())
            .await
            .map_err(|error| ToolExecutionError::Integrity(error.into()))?;
        let shown = shown(&calls);
        if !shown.is_empty() {
            json!({"ok":false,"error":{"code":"run_has_something_to_show","message":format!("Write a normal reply. Calls to report: {}.", shown.join(", "))}})
        } else if owner
            .activity
            .round()
            .iter()
            .filter(|name| !is_work(name))
            .count()
            > 1
            || earlier.iter().any(|call| !is_work(&call.name))
        {
            // The model has not seen those results yet.
            json!({"ok":false,"error":{"code":"results_not_read","message":"Read this round's other results first. If there is still nothing to report, call end_quietly again without them."}})
        } else {
            json!({"ok":true,"note":"End with one short line saying what you checked. It is shown if Work does not end completed, or after any later call except recording Work, unless you call end_quietly again."})
        }
    } else {
        json!({"ok":false,"error":{"code":"not_a_scheduled_run"}})
    };
    JsonDocument::from_value(&result).map_err(|error| {
        ToolExecutionError::Integrity(BtccError::relayed(
            "guided_tool_result_json",
            error.to_string(),
        ))
    })
}
