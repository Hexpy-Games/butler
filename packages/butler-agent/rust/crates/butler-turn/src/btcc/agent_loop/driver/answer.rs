use super::super::answer_join::join_cut;
use super::*;

/// Only a visible final candidate can reach synthesis and Work review.
pub(super) async fn settle_answer(
    input: &Invocation<'_>,
    state: &mut State,
    prepared: &PreparedPolicy,
    reply: Reply,
    iteration: u32,
) -> Result<Step, AgentLoopError> {
    if let Some(step) = settle_progress(input, state, prepared, &reply).await? {
        return Ok(step);
    }
    if let Some(reason) = bookkeeping_reason(state) {
        return continue_answer(input, state, prepared, reason, "").await;
    }
    let mut text = if state.answer_continuation {
        state.answer_continuation = false;
        state.cut_kind = CutKind::Answer;
        std::mem::take(&mut state.cut_answer).trim_end().to_owned()
    } else {
        reply.text.clone()
    };
    if let Some(synthesized) = synthesize_answer(input, state, prepared, &text).await? {
        reject_round_text(prepared);
        text = synthesized;
    }
    match review_answer(input, state, text.clone(), iteration).await? {
        Reviewed::Continue { reason, detail } => {
            if !text.trim().is_empty() {
                state.stall.refused_answer = Some(text);
            }
            continue_answer(input, state, prepared, &reason, &detail).await
        }
        Reviewed::Accept(content) => finish(input, state, Ending::Answer(&content))
            .await
            .map(Step::finished),
    }
}

/// Whether a final candidate may be delivered, for either kind of model.
pub(in crate::btcc::agent_loop) enum Reviewed {
    Accept(String),
    Continue { reason: String, detail: String },
}

/// The Work review, then the Stop hook. `number` tells one ask of the hook
/// from the next.
pub(in crate::btcc::agent_loop) async fn review_answer(
    input: &Invocation<'_>,
    state: &mut State,
    text: String,
    number: u32,
) -> Result<Reviewed, AgentLoopError> {
    let review = input
        .policy
        .review_final_candidate(GuidedInvocation::from(input), &text, number)
        .await
        .map_err(propagated)?;
    match review {
        CandidateDisposition::Continue { reason, detail } => {
            if reason.trim().is_empty() {
                return Err(propagated(super::super::invalid_contract(
                    BtccCode::BtccAgentLoopFinalCandidateObservationMissing,
                )));
            }
            Ok(Reviewed::Continue { reason, detail })
        }
        CandidateDisposition::Accepted(replacement) => {
            let content = replacement
                .filter(|value| !value.trim().is_empty())
                .unwrap_or(text);
            if let Some(reason) = super::super::hooks::stop(
                input.policy,
                GuidedInvocation::from(input),
                &content,
                state.stop_hook_active,
                number,
            )
            .await
            {
                state.stop_hook_active = true;
                return Ok(Reviewed::Continue {
                    reason,
                    detail: String::new(),
                });
            }
            Ok(Reviewed::Accept(content))
        }
    }
}

/// An answer to records alone is checked once against the request.
pub(in crate::btcc::agent_loop) fn bookkeeping_reason(state: &State) -> Option<&'static str> {
    (state.automatic_continuations == 0
        && state.phase == super::super::contracts::LoopPhase::Working
        && super::super::completion::bookkeeping_only(&state.tool_results))
    .then_some("Only progress/bookkeeping is recorded; the request may still be open. Check the original request against the results. Continue any unfinished work. If these records themselves satisfy the request, provide the substantive final answer now; otherwise progress is not completion.")
}

pub(in crate::btcc::agent_loop) const EMPTY_ANSWER: &str =
    "Your previous response was empty. Continue and provide the required result.";

const CUT_ANSWER: &str = "Your previous response reached the output token limit and was cut off. Continue it from where it stopped: begin by repeating its last line exactly, then write the rest. Do not restart or summarize what you already wrote.";

/// Nonfinal rounds and cuts continue before a visible final candidate is considered.
async fn settle_progress(
    input: &Invocation<'_>,
    state: &mut State,
    prepared: &PreparedPolicy,
    reply: &Reply,
) -> Result<Option<Step>, AgentLoopError> {
    if reply.nonfinal {
        return continue_answer(input, state, prepared,
            "Your previous response only reported progress, not a final answer. Continue the request or provide its completed result.",
            "",
        ).await.map(Some);
    }
    if (state.answer_continuation || reply.is_cut())
        && let Some(step) = advance_cut(input, state, prepared, reply).await?
    {
        return Ok(Some(step));
    }
    if reply.is_cut() {
        return continue_cut(input, state, reply).await.map(Some);
    }
    if reply.text.is_empty() && state.cut_answer.is_empty() {
        state.empty_recovery_used = true;
        return continue_answer(input, state, prepared, EMPTY_ANSWER, "")
            .await
            .map(Some);
    }
    Ok(None)
}

/// Only repeated cuts must extend the answer; a Complete round may just close it.
/// Extending a cut answer clears the repeat count for the cut request.
async fn advance_cut(
    input: &Invocation<'_>,
    state: &mut State,
    prepared: &PreparedPolicy,
    reply: &Reply,
) -> Result<Option<Step>, AgentLoopError> {
    let joined = join_cut(&state.cut_answer, &reply.text);
    let added = joined
        .strip_prefix(&state.cut_answer)
        .unwrap_or_default()
        .trim();
    let no_progress = state.answer_continuation
        && reply.is_cut()
        && (added.is_empty() || state.cut_answer.contains(added))
        && !(reply.is_paused() && reply.provider_content_progress);
    state.answer_continuation = true;
    if !no_progress {
        if reply.is_cut() {
            state.stall.refused_answer = None;
        }
        if reply.is_cut() && !added.is_empty() {
            state.stall.resolved(CUT_ANSWER);
        }
        state.cut_answer = joined;
    }
    if let Some(observer) = prepared.ports.stream_observer.as_deref() {
        observer.round_text_continued(&state.cut_answer);
    }
    let limit = crate::btcc::continuation_budget::model_context_byte_limit(
        input.semantic.model.context_window_tokens,
    );
    if no_progress || (reply.is_cut() && state.cut_answer.len() as u64 >= limit) {
        return finish_limit(
            input,
            state,
            if no_progress && reply.is_paused() {
                "provider_pause_not_resumed"
            } else if no_progress {
                "answer_not_extended"
            } else {
                "answer_context_limit"
            },
        )
        .await
        .map(|result| Some(Step::finished(result)));
    }
    Ok(None)
}

/// Pauses resume with the assistant last; token cuts ask for the remaining text.
async fn continue_cut(
    input: &Invocation<'_>,
    state: &mut State,
    reply: &Reply,
) -> Result<Step, AgentLoopError> {
    if reply.is_paused() {
        state.automatic_continuations = state.automatic_continuations.saturating_add(1);
        record_continuation(
            input,
            state,
            "turn.continuation.requested",
            "provider_paused",
        )
        .await;
        Ok(Step::Continue)
    } else {
        request_continuation(input, state, CUT_ANSWER, "").await
    }
}

/// The journal's synthesized answer, when the policy asks for one after tool
/// use and the journal did not accept the model's own candidate.
async fn synthesize_answer(
    input: &Invocation<'_>,
    state: &State,
    prepared: &PreparedPolicy,
    text: &str,
) -> Result<Option<String>, AgentLoopError> {
    let candidate_accepted = !text.is_empty()
        && input
            .policy
            .accept_tool_candidate(GuidedInvocation::from(input), text)
            .await
            .map_err(propagated)?;
    let synthesize = !state.tool_results.is_empty()
        && prepared.final_synthesis.applies_to(text)
        && !candidate_accepted;
    if !synthesize {
        return Ok(None);
    }
    let synthesized = input
        .policy
        .synthesize_final(
            GuidedInvocation::from(input),
            &state.messages,
            state.iteration,
        )
        .await
        .map_err(propagated)?;
    Ok((!synthesized.trim().is_empty()).then_some(synthesized))
}

/// Corrections are observations, never authority to stop the actor.
pub(super) async fn continue_answer(
    input: &Invocation<'_>,
    state: &mut State,
    prepared: &PreparedPolicy,
    reason: &str,
    detail: &str,
) -> Result<Step, AgentLoopError> {
    reject_round_text(prepared);
    request_continuation(input, state, reason, detail).await
}

async fn request_continuation(
    input: &Invocation<'_>,
    state: &mut State,
    reason: &str,
    detail: &str,
) -> Result<Step, AgentLoopError> {
    let observation = note_continuation(input, state, reason, detail).await;
    state.messages.push(ModelRoundMessage::user(
        observation,
        Some("automatic_continuation".into()),
    ));
    Ok(Step::Continue)
}

/// Counts and records one request to go on, and words it for the model.
pub(in crate::btcc::agent_loop) async fn note_continuation(
    input: &Invocation<'_>,
    state: &mut State,
    reason: &str,
    detail: &str,
) -> String {
    state.automatic_continuations = state.automatic_continuations.saturating_add(1);
    // A report correction cannot reopen settled execution. Explicit user
    // steering reopens it through append_observations instead.
    record_continuation(input, state, "turn.continuation.requested", reason).await;
    let shown = if detail.is_empty() {
        reason.to_owned()
    } else {
        format!("{reason}\n{detail}")
    };
    state.feedback_for(reason, &shown)
}

/// Limits produce a truthful visible status, even when no model answer was accepted.
pub(super) async fn finish_limit(
    input: &Invocation<'_>,
    state: &State,
    reason: &str,
) -> Result<AgentLoopResult, AgentLoopError> {
    record_continuation(input, state, "turn.continuation.limit_reached", reason).await;
    let code = if reason == "provider_pause_not_resumed" {
        "provider_pause_not_resumed"
    } else if state.cut_answer.is_empty() && !state.answer_continuation {
        "provider_context_limit_exceeded"
    } else {
        "provider_output_truncated"
    };
    finish_stopped(input, state, code).await
}

pub(in crate::btcc::agent_loop) async fn finish_stopped(
    input: &Invocation<'_>,
    state: &State,
    code: &str,
) -> Result<AgentLoopResult, AgentLoopError> {
    let mut result = finish(input, state, Ending::Answer("")).await?;
    result.runtime_failure = Some(crate::btcc::RuntimeFailure::new(code, false));
    result.terminal_outcome = Some(crate::btcc::TerminalOutcome::Failed);
    Ok(result)
}

pub(super) async fn finish_stalled(
    input: &Invocation<'_>,
    state: &mut State,
) -> Result<AgentLoopResult, AgentLoopError> {
    if input
        .policy
        .awaits_children(GuidedInvocation::from(input))
        .await
        .map_err(propagated)?
    {
        return finish(
            input,
            state,
            Ending::Suspend(SuspensionReason::WaitingForWorker),
        )
        .await;
    }
    let reason = "turn_without_progress";
    record_continuation(input, state, "turn.continuation.limit_reached", reason).await;
    let text = state.stall.refused_answer.take();
    let mut result = finish(
        input,
        state,
        Ending::Answer(text.as_deref().unwrap_or_default()),
    )
    .await?;
    result.terminal_outcome = Some(crate::btcc::TerminalOutcome::Failed);
    if text.is_none() {
        result.runtime_failure = Some(crate::btcc::RuntimeFailure::new(reason, false));
    }
    Ok(result)
}

pub(in crate::btcc::agent_loop) async fn record_continuation(
    input: &Invocation<'_>,
    state: &State,
    kind: &str,
    reason: &str,
) {
    let mut event = crate::btcc::RuntimeTurnEventInput::new(kind);
    event.payload = serde_json::json!({
        "reason": reason, "automaticContinuations": state.automatic_continuations,
        "iteration": state.iteration, "toolResultCount": state.tool_results.len(),
    })
    .as_object()
    .cloned();
    let _ = input.progress.emit(event).await;
}

fn reject_round_text(prepared: &PreparedPolicy) {
    if let Some(observer) = prepared.ports.stream_observer.as_deref() {
        observer.round_text_rejected();
    }
}
