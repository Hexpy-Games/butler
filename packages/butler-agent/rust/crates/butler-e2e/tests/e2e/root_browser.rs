#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test crate HTTP drivers"
)]
//! E2E scenarios of the browser domain (one test binary per domain; see Cargo.toml).
mod anthropic_thinking_history;
mod background_commands;
mod browse_executor;
mod browser_agent;
mod browser_approval;
mod browser_batch;
mod browser_delegation;
mod browser_devtools;
mod browser_downloads;
mod browser_headless;
mod browser_history;
mod browser_image_formats;
mod browser_journey;
mod browser_jspaint;
mod browser_library;
mod browser_long;
mod browser_naver;
mod browser_observation_v2;
mod browser_outputs;
mod browser_parallel;
mod browser_prefix;
mod browser_round2;
mod browser_selection;
mod browser_signin;
mod browser_speed;
mod browser_still_busy;
mod browser_still_delivery;
mod browser_tab_claims;
mod browser_tool_args;
mod browser_usage;
mod browsing_settings;
mod command_wake;
mod documents;
mod downloads_live;
mod favicons;
mod focused_reading;
mod gateway_browser;
mod hedge_v2_stub;
mod image_errors;
mod image_foundation;
mod image_limits;
mod image_only;
mod image_tools;
mod live;
mod reader_tab;
mod research_eval;
mod search_browser;
mod tools_direct_args;
mod web_speed;
// Test-free files shared with other E2E binaries.
#[path = "support/browser_delegation_support.rs"]
mod browser_delegation_support;
#[path = "gateway_pairing/helpers.rs"]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
mod gateway_pairing_helpers;
#[path = "support/mcp_support.rs"]
mod mcp_support;
#[path = "support/memory_fixture.rs"]
mod memory_fixture;
#[path = "support/memory_scripts.rs"]
mod memory_scripts;
#[path = "memory/stubs.rs"]
mod memory_stubs;
#[path = "support/outbound_http_support.rs"]
mod outbound_http_support;
#[path = "support/setup_local_models_support.rs"]
mod setup_local_models_support;
#[path = "support/stop_barrier.rs"]
#[allow(
    clippy::unwrap_used,
    dead_code,
    reason = "test fixture assertions; each binary uses its own part"
)]
mod stop_barrier;
#[path = "support/token_cache_support.rs"]
mod token_cache_support;
#[path = "support/tools_direct_args_support.rs"]
mod tools_direct_args_support;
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
mod connectors {
    pub(crate) mod stub;
}
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
mod deliverables {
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
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
mod steward_presentation {
    pub(crate) mod stub;
}
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
mod update_progress {
    pub(crate) mod history;
}
