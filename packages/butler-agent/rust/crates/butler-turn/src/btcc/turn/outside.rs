use serde_json::Value;

use crate::btcc::{OUTSIDE_STEP_ORIGIN, ScheduleRunContext};

/// The outside-content mark a turn hands to a turn the user starts from it.
pub fn outside_run(context: &Value) -> Option<ScheduleRunContext> {
    let origin = context.get("messageOrigin").and_then(Value::as_str);
    let delivered = origin == Some("connector")
        || context.pointer("/scheduleRun/delivered") == Some(&Value::Bool(true));
    let marked = delivered
        || opened_outside(context)
        || origin == Some(OUTSIDE_STEP_ORIGIN)
        || context.pointer("/scheduleRun/connector_event") == Some(&Value::Bool(true));
    marked.then(|| ScheduleRunContext {
        automation_id: String::new(),
        run_id: String::new(),
        unattended: false,
        browser: None,
        connector_event: true,
        delivered,
        exact_addresses: false,
        scheduled_at: None,
    })
}

/// A later answer whose turn carries the note that it was read from outside.
pub fn read_outside_answer(context: &Value) -> bool {
    context["messageOrigin"] == "question_followup" && context["readOutside"] == true
}

/// The turn opened text from outside Butler midway, and no user asked for its work.
pub fn opened_outside(context: &Value) -> bool {
    context["openedOutside"] == true
}

/// Whether the user typed the message that started this turn.
pub fn user_typed(context: &Value) -> bool {
    context["appPosted"] != true
        && context.get("messageOrigin").is_none()
        && !context["scheduleRun"].is_object()
}

/// Whether a user schedule started this turn.
pub fn user_schedule(context: &Value) -> bool {
    context
        .pointer("/scheduleRun/automation_id")
        .and_then(Value::as_str)
        .is_some_and(|id| !id.is_empty())
        && context.pointer("/scheduleRun/connector_event") != Some(&Value::Bool(true))
}

pub(in crate::btcc) fn user_requested(context: &Value) -> bool {
    outside_run(context).is_none()
        && (user_typed(context)
            || user_schedule(context)
            || context["messageOrigin"] == "question_followup")
}
