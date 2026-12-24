#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test crate HTTP drivers"
)]
//! E2E scenarios of the remote domain (one test binary per domain; see Cargo.toml).
mod butler_account;
mod chatgpt_legacy;
mod chatgpt_plan_usage;
mod chatgpt_session;
mod chatgpt_sign_in;
mod chatgpt_wire;
mod computer_account;
mod computer_ai_connection;
mod computer_chat;
mod computer_chat_retry;
mod computer_environment;
mod computer_model_sync;
mod computer_ssh_key;
mod computers;
mod computers_windows;
mod content_port;
mod credential_store;
mod credentials;
mod external_agy;
#[path = "gateway_pairing.rs"]
mod gateway_pairing;
mod gateway_remote;
mod gateway_rotation;
mod gateway_security;
mod gateway_tunnel;
mod outbound_http;
mod publishing;
mod remote_account;
mod remote_deploy;
mod remote_live;
mod remote_memory;
mod remote_mode;
mod remote_self_calls;
mod remote_session_list;
mod remote_sessions;
mod security_oauth;
mod security_review;
mod session_titles;
mod setup_oauth;
mod tunnel;
// Test-free files shared with other E2E binaries.
#[path = "support/ask_user_support.rs"]
mod ask_user_support;
#[path = "support/mcp_support.rs"]
mod mcp_support;
#[path = "support/memory_fixture.rs"]
mod memory_fixture;
#[path = "support/memory_reset_support.rs"]
mod memory_reset_support;
#[path = "memory_rules/support.rs"]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
mod memory_rules_support;
#[path = "support/outbound_http_support.rs"]
mod outbound_http_support;
#[path = "support/setup_local_models_support.rs"]
mod setup_local_models_support;
#[path = "support/token_cache_support.rs"]
mod token_cache_support;
#[path = "support/tool_steps_support.rs"]
mod tool_steps_support;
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
