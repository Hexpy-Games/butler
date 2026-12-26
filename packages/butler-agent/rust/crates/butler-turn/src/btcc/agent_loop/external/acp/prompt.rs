//! The `session/prompt` exchange: one prompt, then one more for each answer
//! Butler's checks send back.

use serde_json::{Value, json};

use crate::btcc::AgentLoopError;

use super::super::super::state::cancelled;
use super::super::shared::{
    AnswerCheck, ExternalContext, ExternalToolHandler, PromptOutcome, StreamAccumulator,
    check_unless_stopped,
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
            let mut stream = StreamAccumulator::new();
            let blocks: Vec<Value> = texts
                .iter()
                .map(|text| json!({ "type": "text", "text": text }))
                .collect();
            let params = json!({ "sessionId": session_id, "prompt": blocks });
            let response = self
                .request("session/prompt", params, Some(&mut stream), context)
                .await;
            // `None`: the prompt finished, and its answer is still to be checked.
            let ended = match response {
                Ok(RpcOutcome::Response(response)) => {
                    match require_ok(&response, "session/prompt") {
                        Ok(_) => Ok(None),
                        // The child work asked for goes on without the program.
                        Err(_) if context.handler.reply_started(None) => {
                            Ok(Some(PromptOutcome::Waiting))
                        }
                        Err(error) => Err(error),
                    }
                }
                Ok(RpcOutcome::Suspended(continuation)) => {
                    Ok(Some(PromptOutcome::Suspend(continuation)))
                }
                Ok(RpcOutcome::Waiting) => Ok(Some(PromptOutcome::Waiting)),
                Ok(RpcOutcome::ForeignTool(name)) => Ok(Some(PromptOutcome::ForeignTool(name))),
                Ok(RpcOutcome::Eof(message)) => Ok(Some(PromptOutcome::RuntimeFailure(message))),
                Err(error) => Err(error),
            };
            let checked = match ended {
                Ok(None) => check_unless_stopped(context, &stream.text).await,
                Ok(Some(outcome)) => {
                    stream.discard(context.progress).await;
                    return Ok(outcome);
                }
                Err(error) => Err(error),
            };
            match checked {
                Ok(AnswerCheck::Accepted(content)) => {
                    stream.complete(context.progress).await;
                    return Ok(PromptOutcome::Answer(content));
                }
                Ok(AnswerCheck::Continue(next)) => {
                    stream.reject(context.progress).await;
                    texts = vec![next];
                }
                Ok(AnswerCheck::Wait) => {
                    stream.discard(context.progress).await;
                    return Ok(PromptOutcome::Waiting);
                }
                Err(error) => {
                    stream.discard(context.progress).await;
                    return Err(error);
                }
            }
        }
    }
}
