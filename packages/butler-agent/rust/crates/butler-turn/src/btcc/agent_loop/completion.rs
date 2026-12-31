use crate::btcc::identity::stable_json;
use crate::btcc::{
    AgentLoopError, AgentLoopResult, ExecutionRoute, SuspensionReason, TerminalOutcome,
    digest_identity,
};
use butler_core::json::JsonDocument;
use butler_core::tool_protocol::ToolName;
use serde_json::Value;

use super::contracts::{
    AgentLoopEvent, BatchDisposition, CloseoutInput, ModelRoundMessage, ToolOutcome, ToolResult,
};
use super::driver::Invocation;
use super::guided_ports::GuidedInvocation;
use super::ports::propagated;
use super::state::{State, emit};

// Bookkeeping Butler adds to a result; it differs on every call.
const RESULT_BOOKKEEPING_FIELDS: [&str; 11] = [
    "evidence_receipts",
    "evidence_capability_receipts",
    "rejected_evidence_capability_receipts",
    "metrics",
    "duration_ms",
    "durationMs",
    "elapsed_ms",
    "elapsedMs",
    "butler_tool_artifact",
    "timings",
    "public_web_evidence_items",
];

fn reported(output: &JsonDocument) -> Value {
    let Ok(Value::Object(mut object)) = output.read() else {
        return Value::String(output.as_str().to_owned());
    };
    for field in RESULT_BOOKKEEPING_FIELDS {
        object.remove(field);
    }
    Value::Object(object)
}

/// Whether a recorded tool result may still end the loop early.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum OutcomeCheck {
    /// Ask the policy whether the result suspends the turn.
    Evaluate,
    /// Record only; an earlier result in the batch already decided the outcome.
    RecordOnly,
}

/// How a loop execution ends.
pub(super) enum Ending<'a> {
    /// The turn answers with this content (possibly empty).
    Answer(&'a str),
    /// The turn suspends for a reason that carries no continuation.
    Suspend(SuspensionReason),
    /// The turn suspends on a pending authority request with this continuation.
    AwaitAuthority(Box<super::continuation::AuthorityLoopContinuation>),
}

/// Records one tool result in the transcript and asks the policy whether it
/// ends the loop.
pub(super) async fn record_result(
    input: &Invocation<'_>,
    state: &mut State,
    call: &super::contracts::ModelRoundToolCall,
    mut result: ToolResult,
    iteration: u32,
    check: OutcomeCheck,
    restored_call_id: Option<&str>,
) -> Result<Option<ToolOutcome>, AgentLoopError> {
    let timing = super::command_timing::CommandTiming::new("tool_settlement");
    if !bookkeeping(&call.name) {
        let call_identity =
            stable_json(&serde_json::json!([call.name, call.arguments])).map_err(propagated)?;
        let output = result
            .output
            .as_ref()
            .map(|output| match reported(output) {
                Value::String(raw) => Ok(raw),
                value => stable_json(&value),
            })
            .transpose()
            .map_err(propagated)?;
        let result_identity = serde_json::json!([result.ok, result.error, output]);
        state.stall.observed(
            digest_identity(&call_identity),
            digest_identity(&result_identity.to_string()),
            result.ok,
        );
    }
    if let Some(error) = &mut result.error {
        // Records only describe work, so a reworded record refused for the same reason
        // is the same failure.
        let arguments = if bookkeeping(&call.name) {
            Value::Null
        } else {
            Value::Object(call.arguments.clone())
        };
        let identity = stable_json(&serde_json::json!([
            call.name,
            arguments,
            error.code,
            error.field,
            error.message
        ]))
        .map_err(propagated)?;
        let observation = format!(
            "Tool failure for {}: {}. Correct the arguments, resolve prerequisites, or choose another available tool. Do not repeat an unchanged failing operation.",
            call.name, error.message
        );
        error.message = state.feedback_for(&identity, &observation);
    }
    state.tool_results.push(result.clone());
    let message = timed_result_message(input, call, &result, restored_call_id, &timing).await?;
    state.messages.push(message);
    super::state::identify_messages(&mut state.messages, &mut state.next_item_ordinal);
    emit(
        input.observer,
        &AgentLoopEvent::ToolResult {
            iteration,
            result: result.clone(),
        },
    );
    if !result.ok || check == OutcomeCheck::RecordOnly {
        return Ok(None);
    }
    input
        .policy
        .outcome_from_tool_result(GuidedInvocation::from(input), call, &result)
        .await
        .map_err(propagated)
}

/// The model-facing message of one tool result, bounded by the policy.
pub(super) async fn result_message(
    input: &Invocation<'_>,
    call: &super::contracts::ModelRoundToolCall,
    result: &ToolResult,
    restored_call_id: Option<&str>,
) -> Result<ModelRoundMessage, AgentLoopError> {
    let timing = super::command_timing::CommandTiming::new("tool_result_message");
    timed_result_message(input, call, result, restored_call_id, &timing).await
}

async fn timed_result_message(
    input: &Invocation<'_>,
    call: &super::contracts::ModelRoundToolCall,
    result: &ToolResult,
    restored_call_id: Option<&str>,
    timing: &super::command_timing::CommandTiming,
) -> Result<ModelRoundMessage, AgentLoopError> {
    let operation_call_id = input.policy.operation_result_call_id(&call.id).or_else(|| {
        restored_call_id
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
    });
    let references = if let Some(runtime) = input.operation_results {
        runtime
            .references_for_call(&call.name, operation_call_id.as_deref())
            .await
            .map_err(propagated)?
    } else {
        super::operation_result_replay::OperationResultMessageReferences {
            operation_result_call_id: operation_call_id.clone(),
            ..Default::default()
        }
    };
    timing.mark("references_loaded");
    let message = input
        .policy
        .tool_result_message(input.turn, result, &references)
        .await
        .map_err(propagated)?;
    timing.mark("message_prepared");
    Ok(message)
}

pub(super) async fn after_batch(
    input: &Invocation<'_>,
    calls: &[super::contracts::ModelRoundToolCall],
    results: &[ToolResult],
    iteration: u32,
) -> Result<BatchDisposition, AgentLoopError> {
    let _timing = super::command_timing::CommandTiming::new("after_tool_batch");
    input
        .policy
        .after_tool_batch(GuidedInvocation::from(input), calls, results, iteration)
        .await
        .map_err(propagated)
}

pub(super) async fn finish_outcome(
    input: &Invocation<'_>,
    state: &State,
    outcome: Option<ToolOutcome>,
) -> Result<Option<AgentLoopResult>, AgentLoopError> {
    match outcome {
        Some(ToolOutcome::Suspend(reason)) => finish(input, state, Ending::Suspend(reason))
            .await
            .map(Some),
        None => Ok(None),
    }
}

/// Closes the execution out through the policy and assembles the loop result.
pub(super) async fn finish(
    input: &Invocation<'_>,
    state: &State,
    ending: Ending<'_>,
) -> Result<AgentLoopResult, AgentLoopError> {
    let (content, suspension, authority_continuation) = match ending {
        Ending::Answer(content) => (content, None, None),
        Ending::Suspend(SuspensionReason::AuthorityPending) => {
            return Err(propagated(super::invalid_contract(
                crate::btcc::BtccCode::AuthorityContinuationMissing,
            )));
        }
        Ending::Suspend(reason) => ("", Some(reason), None),
        Ending::AwaitAuthority(continuation) => (
            "",
            Some(SuspensionReason::AuthorityPending),
            Some(continuation),
        ),
    };
    let closeout = input
        .policy
        .closeout(
            GuidedInvocation::from(input),
            CloseoutInput {
                content,
                suspension,
            },
        )
        .await
        .map_err(propagated)?;
    let route = route(&state.used_tools, &closeout);
    let content =
        super::answer_prose::without_block_tables(&closeout.content, &closeout.answer_blocks);
    // A failed model round is a visible failure, never an empty answer.
    let runtime_failure = closeout
        .runtime_failure
        .or_else(|| state.runtime_failure.clone());
    let terminal_outcome = (suspension.is_none()
        && runtime_failure.is_none()
        && content.trim().is_empty()
        && closeout.answer_blocks.is_empty()
        && input.semantic.context.empty_response_policy
            == Some(super::contracts::EmptyResponsePolicy::TypedTerminal))
    .then_some(TerminalOutcome::NoVisible);
    let plan = closeout
        .proposal
        .filter(|_| suspension.is_none() && runtime_failure.is_none() && !content.trim().is_empty())
        .map(|title| serde_json::json!({"kind":"proposal","title":title}));
    Ok(AgentLoopResult {
        route,
        content,
        terminal_outcome,
        suspension,
        authority_continuation,
        work_status: closeout.work_status,
        accepted_work_result: closeout.accepted_work_result,
        runtime_failure,
        outputs: closeout.outputs,
        documents: closeout.documents,
        artifacts: closeout.artifacts,
        changed_files: closeout.changed_files,
        answer_blocks: closeout.answer_blocks,
        plan,
        model_identity: closeout.model_identity,
    })
}

/// Managed when durable Work is involved, direct without tools, else assisted.
fn route(used_tools: &[String], closeout: &super::contracts::GuidedCloseout) -> ExecutionRoute {
    if closeout.has_final_work || used_tools.iter().any(|name| durable_work_tool(name)) {
        ExecutionRoute::Managed
    } else if used_tools.is_empty() {
        ExecutionRoute::Direct
    } else {
        ExecutionRoute::Assisted
    }
}

pub(super) fn durable_work_tool(name: &str) -> bool {
    matches!(
        ToolName::parse(name),
        Some(
            ToolName::StartWork
                | ToolName::ContinueWork
                | ToolName::ReplaceWorkPlan
                | ToolName::RecordWorkCheckpoint
                | ToolName::RecordWorkReview
                | ToolName::RecordWorkDisposition
        )
    )
}

/// Progress records carry no evidence that the requested outcome was delivered.
pub(super) fn bookkeeping_only(results: &[ToolResult]) -> bool {
    !results.is_empty()
        && results
            .iter()
            .all(|result| result.ok && bookkeeping(&result.name))
}

fn bookkeeping(name: &str) -> bool {
    durable_work_tool(name)
        || matches!(
            ToolName::parse(name),
            Some(
                ToolName::UpdateTodoList
                    | ToolName::ListTodoList
                    | ToolName::UpdateWorkStreamState
                    | ToolName::ListWorkStreams
            )
        )
}
