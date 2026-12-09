//! Authority suspension, continuation construction, and single-call execution for external turns.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::btcc::{AgentLoopError, BtccCode};

use super::super::CAPABILITY_HANDOFF_HINT;
use super::super::continuation::{AuthorityBatch, AuthorityLoopContinuation, Refusal, RefusedCall};
use super::super::contracts::{
    AuthorityDecision, ModelRoundTool, ModelRoundToolCall, PreparedPolicy, ToolResult,
};
use super::super::driver::{Invocation, batch::refuse_call};
use super::super::guided_ports::GuidedInvocation;
use super::super::ports::propagated;
use super::super::state::{State, validate_decision};
use super::super::tool_batch;

/// Resolves the prompt for this turn: either the rendered user prompt on a fresh turn,
/// or the post-decision resume prompt after handling a parked approval call.
pub(super) async fn resolve_prompt(
    input: &mut Invocation<'_>,
    state: &mut State,
    prepared: &PreparedPolicy,
    tools: &[ModelRoundTool],
) -> Result<Result<String, Box<AuthorityLoopContinuation>>, AgentLoopError> {
    let Some(continuation) = input.semantic.authority.take() else {
        let first = state
            .messages
            .first()
            .map(|message| message.content.to_string());
        return Ok(Ok(first.unwrap_or_default()));
    };
    let Some(decision) = &prepared.authority_decision else {
        let error = super::super::invalid_contract(BtccCode::AuthorityDecisionMissing);
        return Err(propagated(error));
    };
    validate_decision(&continuation, decision)?;
    let Some(call) = continuation
        .batch
        .calls
        .get(continuation.batch.next_call_index)
        .cloned()
    else {
        let error = super::super::invalid_contract(BtccCode::AuthorityContinuationCursorInvalid);
        return Err(propagated(error));
    };
    let batch_tools = if continuation.batch.tools.is_empty() {
        tools
    } else {
        &continuation.batch.tools
    };
    let name = &call.name;
    match decision {
        AuthorityDecision::Allow => {
            let executed = execute_single_call(input, state, batch_tools, &call).await?;
            if let Some(request_ref) = executed.pending_authority {
                let next_continuation =
                    build_continuation(input, batch_tools, &call, request_ref).await?;
                return Ok(Err(next_continuation));
            }
            let result_json = executed
                .result
                .output
                .as_ref()
                .map(|output| output.as_str().to_owned())
                .unwrap_or_else(|| tool_result_value(&executed.result).to_string());
            state.tool_results.push(executed.result);
            Ok(Ok(format!(
                "The user approved `{name}`. Result: {result_json}. Continue the task."
            )))
        }
        AuthorityDecision::Deny => {
            let _ = refuse_call(input, &call, Refusal::Denied, RefusedCall::Pending).await?;
            Ok(Ok(format!(
                "The user denied `{name}`. Do not retry it; continue without it or explain."
            )))
        }
        AuthorityDecision::Modify { input: text } => {
            let _ = refuse_call(input, &call, Refusal::Modified, RefusedCall::Pending).await?;
            Ok(Ok(format!(
                "The user did not approve `{name}` and said: {text}. Continue accordingly."
            )))
        }
    }
}

/// Executes one tool call through the native single-call path (`tool_batch::execute`).
pub(super) async fn execute_single_call(
    input: &Invocation<'_>,
    state: &mut State,
    tools: &[ModelRoundTool],
    call: &ModelRoundToolCall,
) -> Result<tool_batch::ExecutedCall, AgentLoopError> {
    let guided_invocation = GuidedInvocation::from(input);
    let offered = tools.iter().any(|tool| tool.name == call.name);
    let unoffered = !offered
        && input
            .policy
            .runs_unoffered(guided_invocation, &call.name)
            .await
            .map_err(propagated)?;
    let missing_tool_hint = input
        .semantic
        .context
        .execution_policy
        .as_ref()
        .filter(|policy| policy.role != "butler")
        .map(|_| CAPABILITY_HANDOFF_HINT);
    let prepared = tool_batch::prepare(tools, call, unoffered, missing_tool_hint);
    state.used_tools.push(prepared.call.name.clone());
    tool_batch::execute(input.policy, guided_invocation, &prepared)
        .await
        .map_err(propagated)
}

/// Builds the persisted continuation for a single parked external tool call.
pub(super) async fn build_continuation(
    input: &Invocation<'_>,
    tools: &[ModelRoundTool],
    call: &ModelRoundToolCall,
    request_ref: String,
) -> Result<Box<AuthorityLoopContinuation>, AgentLoopError> {
    let code = BtccCode::AuthoritySourceCallMissing;
    let call_id = input
        .policy
        .operation_result_call_id(&call.id)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| propagated(super::super::invalid_contract(code)))?;
    let guided_invocation = GuidedInvocation::from(input);
    let presentation = input
        .policy
        .presentation(guided_invocation)
        .await
        .map_err(propagated)?;
    Ok(Box::new(AuthorityLoopContinuation {
        request_ref,
        call_id,
        messages: Vec::new(),
        next_item_ordinal: 0,
        provider_continuation: None,
        instructions: None,
        stable_provider_cache_prefix: None,
        model_round_index: 0,
        iteration: 0,
        empty_response_recovery_used: false,
        automatic_continuations: 0,
        stop_hook_active: false,
        feedback_counts: BTreeMap::new(),
        tool_results: Vec::new(),
        presentation,
        batch: AuthorityBatch {
            tools: tools.to_vec(),
            calls: vec![call.clone()],
            next_call_index: 0,
            results: Vec::new(),
            concurrent_results: Vec::new(),
            concurrent_call_ids: Vec::new(),
            pending_modifications: Vec::new(),
            first_suspension: None,
        },
        extensions: input.policy.continuation_extensions(),
    }))
}

pub(super) fn tool_result_value(result: &ToolResult) -> Value {
    result
        .output
        .as_ref()
        .and_then(|output| serde_json::from_str::<Value>(output.as_str()).ok())
        .unwrap_or_else(|| json!({ "ok": result.ok, "error": result.error }))
}
