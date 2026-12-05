use butler_core::tool_protocol::ToolName;
use serde::Deserialize;

use crate::btcc::{AgentLoopError, BtccCode, LoopPhase, TurnOptions};

use super::completion::{Ending, finish};
use super::contracts::PreparedPolicy;
use super::driver::{Invocation, Step};
use super::state::{State, begin_final_report};

pub(super) async fn before_request(
    input: &Invocation<'_>,
    state: &mut State,
    prepared: &PreparedPolicy,
) -> Result<Option<Step>, AgentLoopError> {
    let Some(options) = input
        .semantic
        .context
        .execution_policy
        .as_ref()
        .and_then(|policy| policy.extensions.get("turnOptions"))
    else {
        return Ok(None);
    };
    let options = TurnOptions::deserialize(options).map_err(|source| {
        AgentLoopError::Propagate(
            super::invalid_contract(BtccCode::InvalidButlerContext).with_source(source),
        )
    })?;
    let Some(limits) = options.limits else {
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
