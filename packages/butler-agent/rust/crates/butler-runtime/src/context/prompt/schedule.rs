//! Runtime-only schedule notices.
use crate::context::PromptClock;
use butler_turn::btcc::TurnRequest;

pub(super) fn late_notice(
    request: &TurnRequest,
    clock: &dyn PromptClock,
    timezone: &str,
) -> Option<String> {
    let controls = request.execution_controls.as_ref()?.verify().ok()?;
    let due = controls.schedule_run?.scheduled_at?;
    let due_ms = clock.parse_timestamp(&due)?;
    // The admitted message timestamp uses the scheduler's clock, including replay.
    let now_ms = clock
        .parse_timestamp(&request.message.timestamp)
        .unwrap_or_else(|| clock.now_epoch_millis());
    if now_ms.saturating_sub(due_ms) <= butler_core::wall_clock::SCHEDULE_GRACE_MS {
        return None;
    }
    let due = clock.format_local_time(due_ms, timezone).ok()?;
    let now = clock.format_local_time(now_ms, timezone).ok()?;
    Some(format!(
        "This scheduled run was due at {due} but is starting late, at {now}, because Butler could not run it then (for example, the computer was asleep). Cover the whole period up to now, and if you reply, say briefly that it ran late."
    ))
}

pub(super) fn quiet_notice(request: &TurnRequest) -> Option<&'static str> {
    let controls = request.execution_controls.as_ref()?.verify().ok()?;
    controls.schedule_run?.scheduler_started().then_some(
        "If this schedule's request wants a message only when there is something to report, and this run finds nothing, call end_quietly last, after reading every other result, and end with one short line. If you started Work, call it before you record that Work completed. If it asks for a report every time, or you are unsure, reply normally. A command that fails or has no state_effect keeps the run visible, so declare state_effect, and write checks that succeed when they find nothing and still fail on a real error.",
    )
}
