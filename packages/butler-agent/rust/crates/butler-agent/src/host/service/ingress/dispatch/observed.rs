use butler_core::tool_protocol::ToolName;
use butler_turn::btcc::{ScheduleRunContext, ToolJournalRepository};
use serde::Deserialize;
use serde_json::Value;

use super::Envelope;

/// Tools that change nothing and show the user nothing. A tool missing here keeps the reply visible.
const READS: &[ToolName] = &[
    ToolName::ToolSearch,
    ToolName::ToolDescribe,
    ToolName::ConnectorTriage,
    ToolName::ConnectorFetch,
    ToolName::ConnectorRuleList,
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
    ToolName::WebSearch,
    ToolName::WebRead,
    ToolName::ListAutomations,
    ToolName::ListTodoList,
    ToolName::ListWorkStreams,
    ToolName::GetWorkDashboard,
    ToolName::CanonRead,
    ToolName::ListSkills,
    ToolName::LoadSkill,
    ToolName::ReadSkillFile,
];

const REFUSED: &[&str] = &[
    "schedule_permission_required",
    "schedule_signin_off",
    "schedule_payment_off",
    "schedule_question_unavailable",
];

pub(super) async fn mark(
    journal: &ToolJournalRepository,
    envelope: &Envelope,
    actions: &mut [Value],
) {
    let schedule = envelope
        .execution_controls
        .as_ref()
        .and_then(|controls| controls.as_json().get("schedule_run"))
        .and_then(|value| ScheduleRunContext::deserialize(value).ok());
    if !schedule.is_some_and(|run| run.unattended && run.connector_event) {
        return;
    }
    for action in actions {
        if action.pointer("/metadata/kind").and_then(Value::as_str) != Some("final_result") {
            continue;
        }
        let Some(turn_id) = action.pointer("/metadata/turnId").and_then(Value::as_str) else {
            continue;
        };
        if let Ok(calls) = journal.turn_calls(turn_id.to_owned()).await
            && calls.iter().all(|call| {
                call.status == "completed"
                    && ToolName::parse(&call.name).is_some_and(|name| READS.contains(&name))
                    && !call
                        .error_code
                        .as_deref()
                        .is_some_and(|code| REFUSED.contains(&code))
            })
        {
            action["metadata"]["observedOnly"] = true.into();
        }
    }
}
