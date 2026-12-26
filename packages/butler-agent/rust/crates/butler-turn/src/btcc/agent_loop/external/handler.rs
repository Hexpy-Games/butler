//! Per-turn MCP tool and PreToolUse hook handler for external agent loops.

use std::{future::Future, pin::Pin};

use serde_json::{Map, Value};
use tokio::sync::oneshot;

use crate::btcc::AgentLoopError;

use super::super::{
    completion::result_message,
    contracts::{ModelRoundTool, ModelRoundToolCall, ToolCallOrigin},
    driver::Invocation,
    state::State,
};
use super::registry::{ExternalClassifyOutcome, ToolRequest};
use super::resume::{self, RanCalls};
use super::shared::{ExternalToolHandler, ToolDispatchOutcome, claude_may_run};

const APPROVAL_WAIT_TEXT: &str =
    "Waiting for the user's approval. Stop now; this conversation resumes after the decision.";
const FOREIGN_TOOL_TEXT: &str = "Use Butler's tools instead.";

pub(super) struct TurnToolHandler<'a, 'input> {
    pub input: &'a Invocation<'input>,
    pub state: &'a mut State,
    pub tools: &'a [ModelRoundTool],
    /// The id of the runner's current reply and its calls that ran. Stays
    /// `None` for a runner that reports no replies.
    pub reply: Option<(String, RanCalls)>,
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
        let executed =
            resume::execute_single_call(self.input, self.state, self.tools, &call).await?;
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
        if let Some((_, ran)) = &mut self.reply {
            let call_id = self.input.policy.operation_result_call_id(&call.id);
            ran.push(call, executed.result.clone(), call_id.unwrap_or_default());
        }
        self.state.tool_results.push(executed.result);
        let _ = reply.send(Ok(Value::String(message.content.to_string())));
        Ok(ToolDispatchOutcome::Continue)
    }
}

impl ExternalToolHandler for TurnToolHandler<'_, '_> {
    fn reply_started(&mut self, message_id: &str) {
        if self.reply.as_ref().is_none_or(|(id, _)| id != message_id) {
            self.reply = Some((message_id.to_owned(), RanCalls::default()));
        }
    }

    fn handle<'a>(
        &'a mut self,
        request: ToolRequest,
    ) -> Pin<Box<dyn Future<Output = Result<ToolDispatchOutcome, AgentLoopError>> + Send + 'a>>
    {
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
