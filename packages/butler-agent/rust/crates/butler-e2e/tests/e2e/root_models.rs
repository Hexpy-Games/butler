#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test crate HTTP drivers"
)]
//! E2E scenarios of the models domain (one test binary per domain; see Cargo.toml).
mod anthropic_cache;
mod anthropic_requests;
mod attachment_reach;
mod attachment_types;
mod authority_parallel_batch;
mod catalog_provider_truth;
mod chat_routing;
mod composer_fold;
mod custom_model_errors;
mod custom_model_images;
mod default_model;
mod deliverables;
mod environment_key_models;
mod gemini_requests;
mod hosted_providers;
mod live_config;
mod model_catalog_refresh;
mod model_thinking;
mod prompt_hedge;
mod prompt_history;
mod prompt_history_cache;
mod prompt_layout;
mod provider_first_response;
mod quota;
mod quota_gating;
mod raw_reasoning;
mod setup_keys;
mod setup_onboarding;
mod setup_readiness;
mod steward_results;
mod token_cache;
mod turn_continuation;
mod usage;
mod usage_delegated;
mod usage_history;
mod usage_timeline;
mod vault_locked_start;
mod voice_input;
// Test-free files shared with other E2E binaries.
#[path = "support/agent_context_support.rs"]
mod agent_context_support;
#[path = "support/browser_delegation_support.rs"]
mod browser_delegation_support;
#[path = "support/mcp_support.rs"]
mod mcp_support;
#[path = "support/memory_fixture.rs"]
mod memory_fixture;
#[path = "support/purged.rs"]
mod purged;
#[path = "support/setup_local_models_support.rs"]
mod setup_local_models_support;
#[path = "support/steward_presentation_support.rs"]
mod steward_presentation_support;
#[path = "support/token_cache_support.rs"]
mod token_cache_support;
#[path = "support/token_metrics.rs"]
mod token_metrics;
#[path = "support/tool_steps_support.rs"]
mod tool_steps_support;
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
mod access_tiers {
    pub(crate) mod authority;
    pub(crate) mod stub;
}
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
mod app_retention {
    pub(crate) mod seed;
}
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
mod browser_approval {
    pub(crate) mod host;
}
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
mod browser_usage {
    pub(crate) mod stub;
}
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
mod connectors {
    pub(crate) mod stub;
}
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
mod delegate_followup {
    pub(crate) mod stub;
}
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
mod project_workspace {
    pub(crate) mod stub;
}
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
mod steward_presentation {
    pub(crate) mod stub;
}
