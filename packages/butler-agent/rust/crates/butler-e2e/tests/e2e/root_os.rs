#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test crate HTTP drivers"
)]
//! E2E scenarios of the os domain (one test binary per domain; see Cargo.toml).
mod access;
mod access_tiers;
mod authority_permissions;
mod butler_step;
mod cli_launcher;
mod cli_project_folder;
mod cli_remote;
mod cli_reply_language;
mod cli_surface;
mod external_claude;
mod external_one_shot;
mod external_stream;
mod external_work;
mod linux_sandbox;
mod local_zone;
mod long_paths;
mod nfd_paths;
mod process_names;
mod reduce_motion;
mod unicode_delivery;
mod windows_commands;
mod windows_project_sandbox;
mod windows_remote_text;
mod windows_sandbox;
mod windows_startup_xml;
// Test-free files shared with other E2E binaries.
#[path = "support/browser_delegation_support.rs"]
mod browser_delegation_support;
#[path = "support/chats_work_support.rs"]
mod chats_work_support;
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
#[path = "support/stop_barrier.rs"]
#[allow(
    clippy::unwrap_used,
    dead_code,
    reason = "test fixture assertions; each binary uses its own part"
)]
mod stop_barrier;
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
mod app_retention {
    pub(crate) mod seed;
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
