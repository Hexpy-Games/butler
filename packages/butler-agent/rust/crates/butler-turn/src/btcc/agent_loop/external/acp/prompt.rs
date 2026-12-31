//! The `session/prompt` exchange: one prompt, then one more for each answer
//! Butler's checks send back.

use serde_json::{Value, json};

use crate::btcc::AgentLoopError;

use super::super::super::state::cancelled;
use super::super::shared::{
    AnswerCheck, ExternalContext, ExternalToolHandler, PromptOutcome, check_unless_stopped,
    stop_code,
};
use super::{AcpClient, RpcOutcome, require_ok};

impl AcpClient {
    pub(super) async fn prompt<H: ExternalToolHandler>(
        &mut self,
        session_id: &str,
        prompt_text: &str,
        tool_output: Option<&str>,
        context: &mut ExternalContext<'_, H>,
    ) -> Result<PromptOutcome, AgentLoopError> {
        let mut texts: Vec<String> = std::iter::once(prompt_text)
            .chain(tool_output)
            .map(str::to_owned)
            .collect();
        loop {
            // The model is called here; a stop may have arrived since the last reply.
            cancelled(context.cancellation)?;
            let blocks: Vec<Value> = texts
                .iter()
                .map(|text| json!({ "type": "text", "text": text }))
                .collect();
            let params = json!({ "sessionId": session_id, "prompt": blocks });
            let response = self.request("session/prompt", params, true, context).await;
            context
                .stream
                .save_thinking(context.progress, context.model_ref)
                .await;
            match response? {
                RpcOutcome::Response(response) => match require_ok(&response, "session/prompt") {
                    Ok(result) => {
                        if let Some(code) = stop_code(&result["stopReason"]) {
                            return Ok(PromptOutcome::Stopped(code));
                        }
                    }
                    // The child work asked for goes on without the program.
                    Err(_) if context.handler.reply_started(None) => {
                        return Ok(PromptOutcome::Waiting);
                    }
                    Err(error) => return Err(error),
                },
                RpcOutcome::Suspended(continuation) => {
                    return Ok(PromptOutcome::Suspend(continuation));
                }
                RpcOutcome::Waiting => return Ok(PromptOutcome::Waiting),
                RpcOutcome::ForeignTool(name) => return Ok(PromptOutcome::ForeignTool(name)),
                RpcOutcome::Eof(message) => return Ok(PromptOutcome::RuntimeFailure(message)),
            }
            let answer = context.stream.answer(context.stream.last_text());
            match check_unless_stopped(context, &answer).await? {
                AnswerCheck::Accepted(content) => return Ok(PromptOutcome::Answer(content)),
                AnswerCheck::Continue(next) => {
                    context.stream.reject();
                    texts = vec![next];
                }
                AnswerCheck::Wait => return Ok(PromptOutcome::Waiting),
            }
        }
    }
}
