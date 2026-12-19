//! Physical provider request ownership and carrier dispatch.

mod anthropic_cache;
mod anthropic_thinking;
pub(crate) mod chatgpt_plan;
mod continuation;
mod contracts;
mod history_segments;
mod local_stream;
mod output_image;
mod prefix_diagnostics;
mod prompt;
mod redact;
pub(super) mod request_trace;
mod result;
mod round_usage;
mod route;
mod serialize;
mod sizing;
mod stream_usage;
mod thinking_summary;
mod visual;
mod visual_capability;

pub use crate::models::provider::client::ModelProvider;
pub use contracts::{
    PromptCacheRetention, ProviderAuth, ProviderAuthMode, ProviderClock, ProviderConfigFuture,
    ProviderConfigRequest, ProviderObservation, ProviderObservationSink, ProviderPromptCachePolicy,
    ProviderRequestConfig, ProviderRequestConfigPort, ProviderRoundPolicy,
    ProviderVisualCapabilityFuture, ProviderVisualCapabilityPort,
};

mod client;
#[cfg(test)]
mod tests;
