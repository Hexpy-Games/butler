use butler_core::tool_protocol::ToolName;

use crate::btcc::{AgentLoopError, LoopPhase, TurnRunLimits};

use super::completion::{Ending, finish};
use super::contracts::PreparedPolicy;
use super::driver::{Invocation, Step};
use super::state::{State, begin_final_report};

pub(super) async fn before_request(
    input: &Invocation<'_>,
    state: &mut State,
    prepared: &PreparedPolicy,
) -> Result<Option<Step>, AgentLoopError> {
    let Some(limits) = input
        .turn
        .context
        .pointer("/executionPolicy/turnOptions/limits")
        .and_then(|value| serde_json::from_value::<TurnRunLimits>(value.clone()).ok())
    else {
        return Ok(None);
    };
    if state.phase == LoopPhase::FinalReport && state.model_round_index >= limits.max_model_requests
    {
        return finish(input, state, Ending::Answer(""))
            .await
            .map(Step::finished)
            .map(Some);
    }
    if state.phase == LoopPhase::Working
        && (state.model_round_index.saturating_add(1) >= limits.max_model_requests
            || state.tool_rounds >= limits.max_tool_rounds
            || state.started_at.elapsed().as_millis() >= u128::from(limits.max_elapsed_ms))
    {
        let offers_blocks = prepared
            .tools
            .iter()
            .any(|tool| tool.name == ToolName::AnswerBlocks);
        begin_final_report(state, offers_blocks);
    }
    Ok(None)
}
