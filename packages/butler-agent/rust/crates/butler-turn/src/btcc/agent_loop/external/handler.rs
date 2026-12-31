//! Per-turn MCP tool and PreToolUse hook handler for external agent loops.

use serde_json::{Map, Value};
use tokio::sync::oneshot;

use butler_core::tool_protocol::ToolName;

use crate::btcc::AgentLoopError;

use super::super::{
    completion::{after_batch, result_message},
    contracts::{
        BatchDisposition, LoopPhase, ModelRoundTool, ModelRoundToolCall, ToolCallOrigin, ToolResult,
    },
    driver::{
        Invocation,
        answer::{
            EMPTY_ANSWER, Reviewed, bookkeeping_reason, note_continuation, record_continuation,
            review_answer,
        },
        final_report,
    },
    state::{State, final_report_instruction},
    tool_batch::ExecutedCall,
};
use super::registry::{ExternalClassifyOutcome, ToolRequest};
use super::resume::{self, RanCalls};
use super::shared::{
    AnswerCheck, ExternalToolHandler, HandlerFuture, ToolDispatchOutcome, claude_may_run,
};

const APPROVAL_WAIT_TEXT: &str =
    "Waiting for the user's approval. Stop now; this conversation resumes after the decision.";
const FOREIGN_TOOL_TEXT: &str = "Use Butler's tools instead.";
const CHECK_HEADER: &str = "Butler checked this answer before delivering it; this is Butler's check, not a message from the user.";
/// How often one turn's answer is sent back before it is delivered as it is.
const MAX_ANSWER_CHECKS: u32 = 3;

pub(super) struct TurnToolHandler<'a, 'input> {
    pub input: &'a Invocation<'input>,
    pub state: &'a mut State,
    pub tools: &'a [ModelRoundTool],
    /// The id of the runner's current reply and its calls that ran. Stays
    /// `None` for a runner that reports no replies.
    pub reply: Option<(String, RanCalls)>,
    /// What the last call that ran asks of the turn. It takes effect once its
    /// reply is over: the program may have written more calls into it.
    pub disposition: Option<BatchDisposition>,
}

impl TurnToolHandler<'_, '_> {
    /// The hook lets only Butler's tools through; Butler's own tool path then
    /// decides access for the call.
    fn judge(&self, name: &str) -> ExternalClassifyOutcome {
        if claude_may_run(name, self.tools.iter().map(|tool| &tool.name)) {
            ExternalClassifyOutcome::Allow
        } else {
            ExternalClassifyOutcome::Deny(FOREIGN_TOOL_TEXT.to_owned())
        }
    }

    async fn handle_butler_call(
        &mut self,
        name: String,
        arguments: Map<String, Value>,
        reply: oneshot::Sender<Result<Value, String>>,
    ) -> Result<ToolDispatchOutcome, AgentLoopError> {
        let raw_arguments = serde_json::to_string(&Value::Object(arguments.clone()))
            .unwrap_or_else(|_| "{}".into());
        let call = ModelRoundToolCall {
            id: format!("ext-call-{}", uuid::Uuid::new_v4()),
            name,
            arguments,
            raw_arguments,
            origin: Some(ToolCallOrigin::Native),
        };
        // A settled execution runs nothing more.
        let refused =
            self.state.phase == LoopPhase::FinalReport && !final_report::replies_with(&call.name);
        let executed = if refused {
            ExecutedCall::settled(final_report::refuse(self.input, &call).await?)
        } else {
            let earlier_calls = self.reply.as_ref().map_or(&[][..], |(_, ran)| ran.calls());
            resume::execute_single_call(self.input, self.state, self.tools, &call, earlier_calls)
                .await?
        };
        if let Some(request_ref) = executed.pending_authority {
            let _ = reply.send(Ok(Value::String(APPROVAL_WAIT_TEXT.into())));
            let ran = self.reply.take().map(|(_, ran)| ran).unwrap_or_default();
            let continuation = resume::build_continuation(
                self.input,
                self.state,
                self.tools,
                &call,
                request_ref,
                ran,
            )
            .await?;
            return Ok(ToolDispatchOutcome::Suspend(continuation));
        }
        let message = result_message(self.input, &call, &executed.result, None).await?;
        let mut content = message.content.to_string();
        if !refused {
            let (asked, instruction) =
                settle(self.input, self.state, self.tools, &call, &executed.result).await?;
            content.push_str(&instruction);
            self.disposition = Some(asked);
        }
        if let Some((_, ran)) = &mut self.reply {
            let call_id = self.input.policy.operation_result_call_id(&call.id);
            ran.push(call, executed.result.clone(), call_id.unwrap_or_default());
        }
        self.state.tool_results.push(executed.result);
        let _ = reply.send(Ok(Value::String(content)));
        Ok(ToolDispatchOutcome::Continue)
    }
}

/// Asks the policy, as after a direct model's batch, what a call that ran means
/// for the turn, and what to tell the program then: to report, or nothing.
/// A later call of the same reply replaces the answer.
pub(super) async fn settle(
    input: &Invocation<'_>,
    state: &State,
    tools: &[ModelRoundTool],
    call: &ModelRoundToolCall,
    result: &ToolResult,
) -> Result<(BatchDisposition, String), AgentLoopError> {
    let disposition = after_batch(
        input,
        std::slice::from_ref(call),
        std::slice::from_ref(result),
        state.iteration,
    )
    .await?;
    let instruction = if disposition == BatchDisposition::FinalReport {
        let offers_blocks = tools.iter().any(|tool| tool.name == ToolName::AnswerBlocks);
        format!("\n\n{}", final_report_instruction(offers_blocks))
    } else {
        String::new()
    };
    Ok((disposition, instruction))
}

impl TurnToolHandler<'_, '_> {
    /// Applies what the last call asked; returns whether the turn now waits.
    fn apply_disposition(&mut self) -> bool {
        match self.disposition.take() {
            Some(BatchDisposition::Wait) => return true,
            Some(BatchDisposition::FinalReport) => self.state.phase = LoopPhase::FinalReport,
            Some(BatchDisposition::Continue) | None => {}
        }
        false
    }

    /// The checks a direct model's final answer goes through.
    async fn judge_answer(&mut self, text: &str) -> Result<AnswerCheck, AgentLoopError> {
        if self.apply_disposition() {
            return Ok(AnswerCheck::Wait);
        }
        let text = text.trim().to_owned();
        let (reason, detail) = if text.is_empty() {
            (EMPTY_ANSWER.to_owned(), String::new())
        } else if let Some(reason) = bookkeeping_reason(self.state) {
            (reason.to_owned(), String::new())
        } else {
            let number = self.state.automatic_continuations;
            match review_answer(self.input, self.state, text.clone(), number).await? {
                Reviewed::Accept(content) => return Ok(AnswerCheck::Accepted(content)),
                Reviewed::Continue { reason, detail } => (reason, detail),
            }
        };
        if self.state.automatic_continuations >= MAX_ANSWER_CHECKS {
            record_continuation(
                self.input,
                self.state,
                "turn.continuation.limit_reached",
                &reason,
            )
            .await;
            return Ok(AnswerCheck::Accepted(text));
        }
        let note = note_continuation(self.input, self.state, &reason, &detail).await;
        Ok(AnswerCheck::Continue(format!("{CHECK_HEADER}\n\n{note}")))
    }
}

impl ExternalToolHandler for TurnToolHandler<'_, '_> {
    fn reply_started(&mut self, message_id: Option<&str>) -> bool {
        if let Some(message_id) = message_id {
            if self.reply.as_ref().is_some_and(|(id, _)| id == message_id) {
                return false;
            }
            self.reply = Some((message_id.to_owned(), RanCalls::default()));
        }
        self.apply_disposition()
    }

    fn check_answer<'a>(&'a mut self, text: &'a str) -> HandlerFuture<'a, AnswerCheck> {
        Box::pin(self.judge_answer(text))
    }

    fn handle(&mut self, request: ToolRequest) -> HandlerFuture<'_, ToolDispatchOutcome> {
        Box::pin(async move {
            match request {
                ToolRequest::List { reply } => {
                    let _ = reply.send(self.tools.iter().map(Into::into).collect());
                    Ok(ToolDispatchOutcome::Continue)
                }
                ToolRequest::Call {
                    name,
                    arguments,
                    reply,
                } => self.handle_butler_call(name, arguments, reply).await,
                ToolRequest::Classify { name, reply } => {
                    let _ = reply.send(self.judge(&name));
                    Ok(ToolDispatchOutcome::Continue)
                }
            }
        })
    }
}
