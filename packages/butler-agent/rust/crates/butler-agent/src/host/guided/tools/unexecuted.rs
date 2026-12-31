//! The journal entry of a call that was refused before it could run.

use butler_core::json::JsonDocument;
use butler_turn::btcc::{
    BtccError, GuidedInvocation, ModelRoundToolCall, ToolJournalFinish, ToolJournalFinishStatus,
    ToolJournalStart, ToolResult,
};

use super::GuidedTools;
use super::execute::{next_index, remember_provider};
use super::occurrence::occurrence;

pub(super) async fn record_unexecuted(
    owner: &GuidedTools,
    invocation: GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
    result: &ToolResult,
) -> Result<(), BtccError> {
    owner.same_turn(invocation)?;
    let index = next_index(owner);
    let occurrence = occurrence(&owner.binding.turn_id, index, call)
        .map_err(super::GuidedToolError::contract)?;
    let call_id = occurrence.call_id.clone();
    let (effective_name, presentation_args, _) = super::discovery::effective(call);
    remember_provider(owner, &occurrence, &call_id);
    owner
        .activity
        .observe_tool(&owner.binding.turn_id, call, &call_id, invocation.progress)
        .await?;
    owner
        .journal
        .start(ToolJournalStart {
            turn_id: owner.binding.turn_id.clone(),
            call_id: call_id.clone(),
            tool_name: effective_name,
            raw_arguments: call.raw_arguments.clone(),
            arguments: presentation_args,
        })
        .await
        .map_err(BtccError::from)?;
    let body = serde_json::to_string(result).map_err(|error| {
        BtccError::relayed("guided_tool_result_json", error.to_string()).with_source(error)
    })?;
    owner
        .journal
        .finish(ToolJournalFinish {
            call_id,
            status: if result
                .error
                .as_ref()
                .is_some_and(|error| error.code == "hook_denied")
            {
                ToolJournalFinishStatus::Completed
            } else {
                ToolJournalFinishStatus::Cancelled
            },
            result: Some(JsonDocument::from_encoded(body).map_err(|error| {
                BtccError::relayed("guided_tool_result_json", error.to_string()).with_source(error)
            })?),
            changed_files: None,
            error_code: None,
            external_content: false,
            opened_outside: false,
        })
        .await
        .map_err(BtccError::from)
}
