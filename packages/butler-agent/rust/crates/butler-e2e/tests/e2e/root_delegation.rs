#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test crate HTTP drivers"
)]
//! E2E scenarios of the delegation domain (one test binary per domain; see Cargo.toml).
mod ask_user;
mod briefing;
mod butler_step;
mod chats_initiated;
mod chats_replies;
mod chats_work;
mod connectors;
mod conversation_repair;
mod delegate_followup;
mod delegate_host_lost;
mod delegated_batching;
mod delegation_handoff;
mod feature_models;
mod general_clear;
mod loop_review;
mod manage_chats;
mod mcp;
mod one_call_delegation;
mod pending_asks;
mod perf_ask_user;
mod plan_mode;
mod project_source;
mod project_workspace;
#[path = "session_delete_cleanup/purge/support.rs"]
mod purge_support;
#[path = "support/purged.rs"]
mod purged;
mod session_subtasks;
mod setup_local_models;
mod shell_client;
mod steward_direction_failure;
mod steward_direction_finish;
mod steward_direction_followup;
mod steward_interrupted_queue;
mod steward_plan_steps;
mod steward_presentation;
mod subsession_legacy;
mod task_scope;
mod tool_steps;
mod tools;
mod tools_effects;
mod user_work;
mod worker_cap;
mod worker_fallback;
// Test-free files shared with other E2E binaries.
#[path = "support/ask_user_support.rs"]
mod ask_user_support;
#[path = "support/browser_delegation_support.rs"]
mod browser_delegation_support;
#[path = "support/chats_work_support.rs"]
mod chats_work_support;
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
#[path = "support/setup_local_models_support.rs"]
mod setup_local_models_support;
#[path = "support/steward_presentation_support.rs"]
mod steward_presentation_support;
#[path = "support/terminal_history.rs"]
mod terminal_history;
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
    mod handed_results;
    mod joined_commands;
    pub(crate) mod stub;
    mod turn_grants;
}
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
mod authority_permissions {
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
mod browser_outputs {
    pub(crate) mod stub;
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
mod search_browser {
    pub(crate) mod host;
}
