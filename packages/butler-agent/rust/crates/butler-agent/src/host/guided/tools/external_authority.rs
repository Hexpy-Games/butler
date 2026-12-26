//! Closing approvals that an external runner's own tools left parked.

use butler_core::json::JsonDocument;
use butler_turn::btcc::{
    BtccError, GuidedInvocation, ToolExecutionError, ToolJournalFinishStatus, ToolResult,
};

use super::{GuidedTools, execute};

/// Closes the parked call's journal row as cancelled. A closed row stays as it
/// is: versions that let the runner run the call completed it on approval,
/// before the runner started. Returns whether the row was closed as completed.
pub(super) async fn cancel(
    owner: &GuidedTools,
    invocation: GuidedInvocation<'_>,
    call_id: &str,
    result: &ToolResult,
) -> Result<bool, BtccError> {
    owner.same_turn(invocation)?;
    let row = owner
        .journal
        .find_for_turn(owner.binding.turn_id.clone(), call_id.into())
        .await?;
    match row.as_ref().map(|row| row.status.as_str()) {
        Some("completed") => return Ok(true),
        Some("cancelled") => return Ok(false),
        _ => {}
    }
    let encoded = |error: String| BtccError::relayed("guided_tool_result_json", error);
    let result = serde_json::to_string(result).map_err(|error| encoded(error.to_string()))?;
    let result = JsonDocument::from_encoded(result).map_err(|error| encoded(error.to_string()))?;
    execute::finish(
        owner,
        call_id,
        ToolJournalFinishStatus::Cancelled,
        Some(&result),
        false,
    )
    .await
    .map_err(|ToolExecutionError::Integrity(error)| error)?;
    Ok(false)
}
