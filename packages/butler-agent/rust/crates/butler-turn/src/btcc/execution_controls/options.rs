use serde::{Deserialize, Serialize};

use crate::btcc::TurnRequest;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnOptions {
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub memory: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<TurnRunLimits>,
}

impl Default for TurnOptions {
    fn default() -> Self {
        Self {
            memory: true,
            tools: None,
            limits: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnRunLimits {
    pub max_model_requests: u32,
    pub max_tool_rounds: u32,
    pub max_elapsed_ms: u64,
}

impl TurnOptions {
    pub(crate) fn valid(&self) -> bool {
        self.limits.is_none_or(|limits| {
            limits.max_model_requests >= 1
                && limits.max_tool_rounds >= 1
                && limits.max_elapsed_ms >= 1
        }) && self.tools.as_ref().is_none_or(|tools| {
            tools.len() <= 64 && tools.iter().all(|name| !name.trim().is_empty())
        })
    }
}

fn yes() -> bool {
    true
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "Serde passes a field reference"
)]
fn is_true(value: &bool) -> bool {
    *value
}

pub fn turn_options(request: &TurnRequest) -> Option<TurnOptions> {
    request
        .execution_controls
        .as_ref()?
        .verify()
        .ok()?
        .turn_options
}
