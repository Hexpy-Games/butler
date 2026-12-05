use std::path::Path;

use butler_memory::{cognition::NightCount, profile::ProfilingExtractorModelSnapshot};
use butler_models::models::{
    ModelProvider, PromptUsageAttribution, ProviderPromptLifecycle, ProviderPromptPort,
    ProviderPromptRequest, ReasoningEffort,
};
use tokio_util::sync::CancellationToken;

use super::failure;
use crate::host::HostError;

#[derive(Default)]
pub(in crate::host) struct Tally {
    pub calls_left: u32,
    pub model_calls: u32,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub records: u32,
    pub candidates: u32,
    pub activated: u32,
}

impl Tally {
    pub(super) fn new(calls: u32) -> Self {
        Self {
            calls_left: calls,
            ..Self::default()
        }
    }

    pub(super) fn entry(&self, night: &str, ts: &str, version: &str, status: String) -> NightCount {
        NightCount {
            night: night.into(),
            ts: ts.into(),
            version: version.into(),
            status,
            model_calls: self.model_calls,
            input_tokens: self.input_tokens,
            output_tokens: self.output_tokens,
            records: self.records,
            candidates: self.candidates,
            activated: self.activated,
        }
    }
}

pub(in crate::host) struct ModelCaller<'a> {
    pub provider: &'a ModelProvider,
    pub model: &'a ProfilingExtractorModelSnapshot,
    pub data_root: &'a Path,
    pub cancellation: &'a CancellationToken,
}

impl ModelCaller<'_> {
    /// None when the night's call budget is spent.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "Provider token totals are finite nonnegative values stored as integers"
    )]
    pub(super) async fn ask(
        &self,
        tally: &mut Tally,
        task: &'static str,
        instructions: &'static str,
        prompt: &str,
    ) -> Result<Option<String>, HostError> {
        if tally.calls_left == 0 {
            return Ok(None);
        }
        tally.calls_left -= 1;
        tally.model_calls += 1;
        let effort: ReasoningEffort = serde_json::from_value(serde_json::Value::String(
            self.model.reasoning_effort.clone(),
        ))
        .map_err(failure)?;
        let root = self.data_root.to_string_lossy();
        let attribution = PromptUsageAttribution::for_phase(task);
        let reply = self
            .provider
            .run_prompt(
                ProviderPromptRequest {
                    prompt,
                    model: Some(&self.model.effective_model),
                    reasoning_effort: Some(&effort),
                    instructions: Some(instructions),
                    response_format: None,
                    cache_scope: Some("feedback-loop"),
                    cache_boundary: None,
                    cancellation: self.cancellation.child_token(),
                    attachments: &[],
                    butler_data: Some(&root),
                    usage_attribution: Some(&attribution),
                    stream_observer: None,
                    provider_retry_attempts: None,
                },
                ProviderPromptLifecycle::none(),
            )
            .await
            .map_err(failure)?;
        if let Some(usage) = reply.usage {
            let input_tokens = usage.prompt_tokens.unwrap_or(0.0);
            if input_tokens.is_finite() && input_tokens >= 0.0 {
                tally.input_tokens += input_tokens as u64;
            }
            if usage.output_tokens.is_finite() && usage.output_tokens >= 0.0 {
                tally.output_tokens += usage.output_tokens as u64;
            }
        }
        Ok(Some(reply.text))
    }
}
