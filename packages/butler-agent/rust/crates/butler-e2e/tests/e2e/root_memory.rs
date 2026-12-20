#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test crate HTTP drivers"
)]
//! E2E scenarios of the memory domain (one test binary per domain; see Cargo.toml).
mod agent_context;
mod agent_import;
mod alias_index_drop;
mod alias_postings_compact;
mod anthropic_output_limit;
mod app_retention;
mod briefing_effort;
mod briefing_shutdown;
mod chats_proposals;
mod composer_decoration;
mod context_telemetry;
mod data_perf;
mod embed_download;
mod full_reset;
mod memory;
mod memory_consolidation;
mod memory_existing;
mod memory_feedback;
mod memory_feedback_delivery;
mod memory_feedback_review;
mod memory_hot_cache;
mod memory_idle;
mod memory_import;
mod memory_instructions;
mod memory_management;
mod memory_model_cleanup;
mod memory_patterns;
mod memory_profile_capture;
mod memory_profile_reset;
mod memory_reset;
mod memory_wiring;
mod memory_wiring_more;
mod personalization;
mod personalization_defaults;
mod project_artifacts;
mod smart_groups;
// Test-free files shared with other E2E binaries.
#[path = "support/agent_context_support.rs"]
mod agent_context_support;
#[path = "support/memory_fixture.rs"]
mod memory_fixture;
#[path = "support/memory_reset_support.rs"]
mod memory_reset_support;
#[path = "support/memory_scripts.rs"]
mod memory_scripts;
#[path = "memory/stubs.rs"]
mod memory_stubs;
#[path = "support/outbound_http_support.rs"]
mod outbound_http_support;
#[path = "support/terminal_history.rs"]
mod terminal_history;
#[path = "support/token_cache_support.rs"]
mod token_cache_support;
#[path = "support/transcript_history.rs"]
#[allow(clippy::unwrap_used, reason = "test fixture assertions")]
mod transcript_history;
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
mod access_tiers {
    pub(crate) mod stub;
}
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
mod chats_initiated {
    pub(crate) mod support;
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
mod idle_resources {
    pub(crate) mod writes;
}
