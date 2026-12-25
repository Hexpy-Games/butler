//! Per-turn MCP tool and PreToolUse hook handler for external agent loops.

use std::{future::Future, pin::Pin};

use serde_json::{Map, Value, json};
use tokio::sync::oneshot;

use crate::btcc::{AccessDecision, AgentLoopError};

use super::super::{
    completion::result_message,
    continuation::AuthorityLoopContinuation,
    contracts::{ModelRoundTool, ModelRoundToolCall, ToolCallOrigin},
    driver::Invocation,
    guided_ports::GuidedInvocation,
    ports::propagated,
    state::State,
};
use super::claude_tools::{
    MappedClaudeTool, canonical_input_json, deny_reason_text, map_claude_tool,
    permission_tool_descriptor,
};
use super::dialect::Dialect;
use super::registry::{ExternalClassifyOutcome, ExternalToolDescriptor, ToolRequest};
use super::resume::{self, OneShotApproval};
use super::shared::{ExternalToolHandler, ToolDispatchOutcome};

const APPROVAL_WAIT_TEXT: &str =
    "Waiting for the user's approval. Stop now; this conversation resumes after the decision.";

enum ExternalJudgment {
    Allow,
    Deny(String),
    Suspend(Box<AuthorityLoopContinuation>),
}

pub(super) struct TurnToolHandler<'a, 'input> {
    pub input: &'a Invocation<'input>,
    pub state: &'a mut State,
    pub tools: &'a [ModelRoundTool],
    pub dialect: Dialect,
    pub one_shot_approval: Option<OneShotApproval>,
}

impl TurnToolHandler<'_, '_> {
    async fn judge_external_call(
        &mut self,
        name: String,
        arguments: Map<String, Value>,
    ) -> Result<ExternalJudgment, AgentLoopError> {
        let (mapped_name, mapped_arguments) = match map_claude_tool(&name, &arguments) {
            MappedClaudeTool::Allow => return Ok(ExternalJudgment::Allow),
            MappedClaudeTool::Deny(reason) => return Ok(ExternalJudgment::Deny(reason)),
            MappedClaudeTool::Call { name, arguments } => (name, arguments),
        };
        let canonical = canonical_input_json(&mapped_arguments);
        if self.one_shot_approval.as_ref().is_some_and(|grant| {
            grant.tool_name == mapped_name && grant.canonical_input == canonical
        }) {
            self.one_shot_approval = None;
            return Ok(ExternalJudgment::Allow);
        }
        let call_id = format!("ext-call-{}", uuid::Uuid::new_v4());
        let mapped_raw = serde_json::to_string(&Value::Object(mapped_arguments.clone()))
            .unwrap_or_else(|_| "{}".into());
        let mapped_call = ModelRoundToolCall {
            id: call_id.clone(),
            name: mapped_name,
            arguments: mapped_arguments,
            raw_arguments: mapped_raw,
            origin: Some(ToolCallOrigin::External),
        };
        let guided = GuidedInvocation::from(self.input);
        match self
            .input
            .policy
            .classify(guided, &mapped_call)
            .await
            .map_err(propagated)?
        {
            AccessDecision::Allow => Ok(ExternalJudgment::Allow),
            AccessDecision::Deny(reason) => Ok(ExternalJudgment::Deny(deny_reason_text(reason))),
            AccessDecision::Ask(_) => {
                self.admit_external_ask(guided, &mapped_call, call_id, name, arguments)
                    .await
            }
        }
    }

    async fn admit_external_ask(
        &self,
        guided: GuidedInvocation<'_>,
        mapped_call: &ModelRoundToolCall,
        call_id: String,
        name: String,
        arguments: Map<String, Value>,
    ) -> Result<ExternalJudgment, AgentLoopError> {
        match self.input.policy.admit_external(guided, mapped_call).await {
            Ok(None) => Ok(ExternalJudgment::Allow),
            Ok(Some(request_ref)) => {
                let original_raw = serde_json::to_string(&Value::Object(arguments.clone()))
                    .unwrap_or_else(|_| "{}".into());
                let original_call = ModelRoundToolCall {
                    id: call_id,
                    name,
                    arguments,
                    raw_arguments: original_raw,
                    origin: Some(ToolCallOrigin::External),
                };
                let continuation = resume::build_continuation(
                    self.input,
                    self.state,
                    self.tools,
                    &original_call,
                    request_ref,
                )
                .await?;
                Ok(ExternalJudgment::Suspend(continuation))
            }
            Err(error) => Ok(ExternalJudgment::Deny(error.message().to_owned())),
        }
    }

    async fn handle_permission_tool(
        &mut self,
        arguments: &Map<String, Value>,
        reply: oneshot::Sender<Result<Value, String>>,
    ) -> Result<ToolDispatchOutcome, AgentLoopError> {
        let tool_name = arguments
            .get("tool_name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let input_value = arguments
            .get("input")
            .cloned()
            .unwrap_or_else(|| Value::Object(Map::new()));
        let input_map = input_value.as_object().cloned().unwrap_or_default();
        match self.judge_external_call(tool_name, input_map).await? {
            ExternalJudgment::Allow => {
                let body = json!({ "behavior": "allow", "updatedInput": input_value }).to_string();
                let _ = reply.send(Ok(Value::String(body)));
                Ok(ToolDispatchOutcome::Continue)
            }
            ExternalJudgment::Deny(reason) => {
                let body = json!({ "behavior": "deny", "message": reason }).to_string();
                let _ = reply.send(Ok(Value::String(body)));
                Ok(ToolDispatchOutcome::Continue)
            }
            ExternalJudgment::Suspend(continuation) => {
                let body = json!({ "behavior": "deny", "message": APPROVAL_WAIT_TEXT }).to_string();
                let _ = reply.send(Ok(Value::String(body)));
                Ok(ToolDispatchOutcome::Suspend(continuation))
            }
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
            let continuation =
                resume::build_continuation(self.input, self.state, self.tools, &call, request_ref)
                    .await?;
            return Ok(ToolDispatchOutcome::Suspend(continuation));
        }
        let message = result_message(self.input, &call, &executed.result, None).await?;
        self.state.tool_results.push(executed.result);
        let _ = reply.send(Ok(Value::String(message.content.to_string())));
        Ok(ToolDispatchOutcome::Continue)
    }
}

impl ExternalToolHandler for TurnToolHandler<'_, '_> {
    fn handle<'a>(
        &'a mut self,
        request: ToolRequest,
    ) -> Pin<Box<dyn Future<Output = Result<ToolDispatchOutcome, AgentLoopError>> + Send + 'a>>
    {
        Box::pin(async move {
            match request {
                ToolRequest::List { reply } => {
                    let mut descriptors: Vec<ExternalToolDescriptor> =
                        self.tools.iter().map(Into::into).collect();
                    if self.dialect == Dialect::Claude {
                        descriptors.push(permission_tool_descriptor());
                    }
                    let _ = reply.send(descriptors);
                    Ok(ToolDispatchOutcome::Continue)
                }
                ToolRequest::Call {
                    name,
                    arguments,
                    reply,
                } => {
                    if self.dialect == Dialect::Claude && name == "permission" {
                        self.handle_permission_tool(&arguments, reply).await
                    } else {
                        self.handle_butler_call(name, arguments, reply).await
                    }
                }
                ToolRequest::Classify {
                    name,
                    arguments,
                    reply,
                } => match self.judge_external_call(name, arguments).await? {
                    ExternalJudgment::Allow => {
                        let _ = reply.send(ExternalClassifyOutcome::Allow);
                        Ok(ToolDispatchOutcome::Continue)
                    }
                    ExternalJudgment::Deny(reason) => {
                        let _ = reply.send(ExternalClassifyOutcome::Deny(reason));
                        Ok(ToolDispatchOutcome::Continue)
                    }
                    ExternalJudgment::Suspend(continuation) => {
                        let _ = reply
                            .send(ExternalClassifyOutcome::Deny(APPROVAL_WAIT_TEXT.to_owned()));
                        Ok(ToolDispatchOutcome::Suspend(continuation))
                    }
                },
            }
        })
    }
}
