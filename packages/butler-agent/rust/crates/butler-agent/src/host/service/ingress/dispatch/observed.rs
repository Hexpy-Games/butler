use butler_core::tool_protocol::ToolName;
use butler_turn::btcc::{ScheduleRunContext, ToolJournalRepository};
use serde::Deserialize;
use serde_json::Value;

use super::Envelope;
use crate::host::guided::quiet_run;

const REFUSED: &str = "schedule_permission_required";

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
    let Some(run) = schedule else { return };
    let connector = run.unattended && run.connector_event;
    if !connector && !run.scheduler_started() {
        return;
    }
    for action in actions {
        if action.pointer("/metadata/kind").and_then(Value::as_str) != Some("final_result") {
            continue;
        }
        let Some(turn_id) = action.pointer("/metadata/turnId").and_then(Value::as_str) else {
            continue;
        };
        let Ok(calls) = journal.turn_calls(turn_id.to_owned()).await else {
            continue;
        };
        if connector {
            if calls.iter().all(|call| {
                call.status == "completed"
                    && ToolName::parse(&call.name).is_some_and(|name| {
                        quiet_run::LOOKS.contains(&name)
                            || matches!(
                                name,
                                ToolName::ConnectorTriage
                                    | ToolName::ConnectorFetch
                                    | ToolName::ConnectorRuleList
                            )
                    })
                    && call.error_code.as_deref() != Some(REFUSED)
            }) {
                action["metadata"]["observedOnly"] = true.into();
            }
        } else if quiet_run::is_quiet(&calls) {
            action["metadata"]["quietRun"] = true.into();
        }
    }
}
