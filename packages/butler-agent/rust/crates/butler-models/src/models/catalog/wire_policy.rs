//! Model identities with provider-specific wire behavior, owned by the catalog.
pub const ZAI_IMAGE_MODEL: &str = include_str!("zai-image-model.txt");
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// How a model's API takes the reasoning choice, where models of one provider differ.
/// A row without it uses the provider's usual form.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningWire {
    /// Adaptive thinking with an effort.
    Adaptive,
    /// Thinking with a token budget.
    Budget,
    /// An effort field.
    Effort,
}

/// Hosted chat extensions, declared by the provider rather than the carrier.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ChatWirePolicy {
    /// The strongest `response_format` the provider's chat API accepts.
    pub structured_output: ChatStructuredOutput,
    pub reasoning_request: ChatReasoningRequest,
    pub reasoning_response_field: Option<ChatReasoningField>,
    pub reasoning_history: ChatReasoningHistory,
    pub tool_choice_required_while_thinking: bool,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatStructuredOutput {
    /// `json_schema` with the schema on the wire.
    #[default]
    JsonSchema,
    /// `json_object`; the schema goes into the instructions.
    JsonObject,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatReasoningRequest {
    #[default]
    None,
    ReasoningEffort,
    ThinkingToggleWithEffort,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatReasoningField {
    ReasoningContent,
    Reasoning,
}
impl ChatReasoningField {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReasoningContent => "reasoning_content",
            Self::Reasoning => "reasoning",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatReasoningHistory {
    #[default]
    Omit,
    Echo,
}

impl ChatWirePolicy {
    /// Explicit `none` disables thinking; absent effort leaves provider defaults.
    /// Callers pass only an effort the model offers.
    pub fn apply(self, body: &mut Map<String, Value>, effort: Option<&str>) {
        let thinking = effort != Some("none");
        match self.reasoning_request {
            ChatReasoningRequest::None => return,
            ChatReasoningRequest::ReasoningEffort => {}
            ChatReasoningRequest::ThinkingToggleWithEffort => {
                body.insert(
                    "thinking".into(),
                    json!({"type":if thinking {"enabled"} else {"disabled"}}),
                );
                if thinking
                    && !self.tool_choice_required_while_thinking
                    && body
                        .get("tool_choice")
                        .is_some_and(|choice| choice == "required" || choice.is_object())
                {
                    body.insert("tool_choice".into(), "auto".into());
                }
            }
        }
        if let Some(effort) = effort {
            body.insert("reasoning_effort".into(), effort.into());
        }
    }
}
