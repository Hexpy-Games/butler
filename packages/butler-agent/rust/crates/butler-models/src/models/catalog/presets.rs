//! Per-provider default model presets. Each setup provider carries a static
//! `presets.routine` entry: the model and effort a new user starts with.

use serde::{Deserialize, Serialize};

use super::ReasoningEffort;

/// A default model choice: a catalog model ref and the effort to run it at.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ModelPreset {
    /// Namespaced model ref, e.g. `openai/gpt-6.1-sol`.
    pub model: String,
    /// Reasoning effort the preset runs at.
    #[serde(default = "no_effort")]
    pub effort: ReasoningEffort,
}

impl super::ModelCatalogSnapshot {
    /// Lightweight query planning stays on the conversation's provider.
    pub fn search_planning_preset(&self, provider_id: &str) -> Option<ModelPreset> {
        let presets = self.static_catalog.provider_presets(provider_id)?;
        Some(presets.planning.unwrap_or(presets.routine))
    }
}

/// The presets one provider carries.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ProviderPresets {
    /// Everyday default: the latest balanced-tier model at medium effort.
    pub routine: ModelPreset,
    /// Lightweight query planning; providers without one use routine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planning: Option<ModelPreset>,
    /// Acceptance-tested browsing choice; absent until results exist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub browsing: Option<ModelPreset>,
}

/// How a provider bills requests made with an API key.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiKeyBilling {
    /// Per token, at the model's list price.
    PerToken,
    /// Against a subscription plan's quota (e.g. the GLM Coding Plan).
    Subscription,
}

/// Static per-provider catalog entry.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct StaticProviderEntry {
    pub(crate) provider_id: String,
    pub(crate) api_key_billing: ApiKeyBilling,
    pub(crate) presets: ProviderPresets,
    #[serde(default)]
    pub(crate) chat_wire_policy: super::ChatWirePolicy,
}

fn no_effort() -> ReasoningEffort {
    ReasoningEffort::None
}

/// Output tokens to keep free of a context window. The window holds input and
/// output together, so output never keeps more than half of it.
pub(crate) fn output_reserve(context: Option<f64>, max_output: Option<f64>) -> Option<f64> {
    max_output.map(|max| {
        context
            .filter(|value| *value > 0.0)
            .map_or(max, |value| max.min((value / 2.0).floor()))
    })
}

impl super::ModelProviderMetadata {
    /// The output limit as requests and context sizing use it.
    pub fn output_reserve(&self) -> Option<f64> {
        output_reserve(self.context_window_tokens, self.max_output_tokens)
    }

    /// Models without effort controls run presets with no effort.
    pub fn supports_preset_effort(&self, effort: ReasoningEffort) -> bool {
        if self.reasoning_efforts.is_empty() {
            effort == ReasoningEffort::None
        } else {
            self.reasoning_efforts.contains(&effort)
        }
    }

    /// Whether a request may send this effort: only a level the model offers.
    pub fn offers_effort(&self, effort: &str) -> bool {
        self.reasoning_efforts
            .iter()
            .any(|value| *value != ReasoningEffort::Default && value.as_str() == effort)
    }

    /// The effort to send: `requested` when the model offers it, else the model's own default.
    pub fn effort_or_default(&self, requested: ReasoningEffort) -> ReasoningEffort {
        if self.reasoning_efforts.contains(&requested) {
            requested
        } else {
            self.default_reasoning_effort
        }
    }
}
