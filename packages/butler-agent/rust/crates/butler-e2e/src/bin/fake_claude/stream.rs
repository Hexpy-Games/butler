use std::path::{Path, PathBuf};

use butler_e2e::e2e::fake_env::{with_relation_id, with_work_id};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    FakeClaude, FakeClaudeError,
    steps::{CallStep, HookStep, Step, message_id},
    wait_for_file,
};

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub(super) struct StreamStep {
    thinking: Vec<String>,
    text: Vec<String>,
    hold: Option<PathBuf>,
    calls: Vec<CallStep>,
    then: Option<StreamTail>,
    stop_reason: Option<String>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct StreamTail {
    text: Vec<String>,
    calls: Vec<CallStep>,
}

impl FakeClaude {
    pub(super) async fn run_steps(
        &mut self,
        steps: Vec<Step>,
    ) -> Result<(String, bool, Option<String>), FakeClaudeError> {
        let mut said = String::new();
        let mut last_result = String::new();
        let mut steps = steps.into_iter().peekable();
        while let Some(step) = steps.next() {
            match step {
                Step::Stream { stream } => {
                    said = self.run_stream(&stream, &mut last_result).await?;
                    if let Some(reason) = stream.stop_reason {
                        if steps.peek().is_none() {
                            return Ok((said, false, Some(reason)));
                        }
                        if reason == "max_tokens" {
                            self.write_json(&json!({
                                "type": "user", "message": {"role": "user", "content": []}
                            }))
                            .await?;
                        }
                    }
                }
                Step::Call { call } => {
                    last_result = self.call_butler(&message_id(), call).await?;
                }
                Step::Reply { reply } => {
                    let id = message_id();
                    for call in reply {
                        last_result = self.call_butler(&id, call).await?;
                    }
                }
                Step::Builtin { builtin } => self.run_builtin(builtin).await?,
                Step::Hook { hook } => {
                    let decision = self.call_hook(&hook).await?;
                    self.append_line(&format!("decision={decision} {}", hook.tool_name))?;
                }
                Step::List { list: true } => self.log_mcp_tools().await?,
                Step::List { list: false } => {}
                Step::Wait { wait_for } => wait_for_file(&wait_for).await,
                Step::Linger { linger_until } => self.linger_until = Some(linger_until),
                Step::Fail { fail } => return Ok((fail, true, None)),
                Step::Notice { notice } => {
                    self.write_json(&json!({
                        "type": "assistant", "error": "max_output_tokens",
                        "message": {"id": message_id(), "role": "assistant", "model": "<synthetic>",
                            "content": [{"type": "text", "text": notice}]}
                    }))
                    .await?;
                    return Ok((notice, true, Some("stop_sequence".to_owned())));
                }
                Step::Say { say } => {
                    let say = say.replace("$LAST_RESULT", &last_result);
                    let id = message_id();
                    let content = json!([{"type": "text", "text": say}]);
                    self.write_json(&json!({
                        "type": "assistant",
                        "message": {"id": id, "role": "assistant", "content": content}
                    }))
                    .await?;
                    said = say;
                }
            }
        }
        Ok((said, false, None))
    }

    /// Calls a Butler tool as the CLI does: the model's `tool_use`, the hook,
    /// the MCP call, then the `tool_result`.
    async fn call_butler(
        &mut self,
        message: &str,
        call: CallStep,
    ) -> Result<String, FakeClaudeError> {
        let hook = self.tool_hook(&call);
        let id = self.write_tool_use(message, &hook).await?;
        self.dispatch_call(&call.name, &hook, &id).await
    }

    fn tool_hook(&self, call: &CallStep) -> HookStep {
        HookStep {
            tool_name: format!("mcp__butler__{}", call.name),
            tool_input: with_relation_id(
                &with_work_id(&call.arguments, &self.work_id),
                &self.relation_id,
            ),
        }
    }

    async fn dispatch_call(
        &mut self,
        name: &str,
        hook: &HookStep,
        id: &str,
    ) -> Result<String, FakeClaudeError> {
        let (text, is_error) = if self.call_hook(hook).await? == "allow" {
            self.call_mcp_tool(name, &hook.tool_input).await?
        } else {
            ("Denied by the hook.".to_owned(), true)
        };
        self.note_ids(&text);
        self.write_tool_result(id, &text, is_error).await?;
        self.append_line(&format!("tool_result={}", text.replace('\n', " ")))?;
        Ok(text)
    }

    async fn run_stream(
        &mut self,
        step: &StreamStep,
        last_result: &mut String,
    ) -> Result<String, FakeClaudeError> {
        let id = message_id();
        self.stream_event(json!({"type":"message_start","message":{"id":id,"content":[]}}))
            .await?;
        let mut index = 0;
        if !step.thinking.is_empty() {
            self.stream_block(&id, index, "thinking", &step.thinking, None)
                .await?;
            index += 1;
        }
        let mut text = String::new();
        let mut calls = Vec::new();
        let parts = std::iter::once((&step.text, &step.calls, step.hold.as_deref()))
            .chain(step.then.iter().map(|tail| (&tail.text, &tail.calls, None)));
        for (chunks, part_calls, hold) in parts {
            if !chunks.is_empty() {
                text.push_str(&self.stream_block(&id, index, "text", chunks, hold).await?);
                index += 1;
            }
            for call in part_calls {
                let hook = self.tool_hook(call);
                let tool_id = message_id();
                self.stream_event(json!({
                    "type":"content_block_start","index":index,
                    "content_block":{"type":"tool_use","id":tool_id,"name":hook.tool_name,"input":{}}
                }))
                .await?;
                self.stream_event(json!({
                    "type":"content_block_delta","index":index,
                    "delta":{"type":"input_json_delta","partial_json":hook.tool_input.to_string()}
                }))
                .await?;
                self.write_json(&json!({
                    "type":"assistant","message":{"id":id,"role":"assistant","content":[
                        {"type":"tool_use","id":tool_id,"name":hook.tool_name,"input":hook.tool_input}
                    ]}
                }))
                .await?;
                self.stream_event(json!({"type":"content_block_stop","index":index}))
                    .await?;
                calls.push((&call.name, hook, tool_id));
                index += 1;
            }
        }
        let reason = step.stop_reason.as_deref().unwrap_or(if calls.is_empty() {
            "end_turn"
        } else {
            "tool_use"
        });
        self.stream_event(json!({"type":"message_delta","delta":{"stop_reason":reason}}))
            .await?;
        self.stream_event(json!({"type":"message_stop"})).await?;
        for (name, hook, tool_id) in calls {
            *last_result = self.dispatch_call(name, &hook, &tool_id).await?;
        }
        Ok(text)
    }

    async fn stream_block(
        &mut self,
        id: &str,
        index: usize,
        kind: &str,
        parts: &[String],
        hold: Option<&Path>,
    ) -> Result<String, FakeClaudeError> {
        self.stream_event(json!({
            "type":"content_block_start","index":index,"content_block":{"type":kind,(kind):""}
        }))
        .await?;
        let mut aggregate = String::new();
        for (part_index, part) in parts.iter().enumerate() {
            let part = if kind == "thinking" && !self.args.thinking_summaries {
                ""
            } else {
                part
            };
            aggregate.push_str(part);
            self.stream_event(json!({
                "type":"content_block_delta","index":index,
                "delta":{"type":format!("{kind}_delta"),(kind):part}
            }))
            .await?;
            if part_index == 0
                && let Some(hold) = hold
            {
                wait_for_file(hold).await;
            }
        }
        self.write_json(&json!({
            "type":"assistant","message":{"id":id,"role":"assistant","content":[
                {"type":kind,(kind):aggregate}
            ]}
        }))
        .await?;
        self.stream_event(json!({"type":"content_block_stop","index":index}))
            .await?;
        Ok(aggregate)
    }

    async fn stream_event(&mut self, event: Value) -> Result<(), FakeClaudeError> {
        if self.args.partial_messages {
            self.write_json(
                &json!({"type":"stream_event","event":event,"parent_tool_use_id":null}),
            )
            .await?;
        }
        Ok(())
    }
}
