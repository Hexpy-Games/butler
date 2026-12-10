#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test crate HTTP drivers"
)]
//! E2E scenarios of the app domain (one test binary per domain; see Cargo.toml).
mod acceptance_payload;
mod acceptance_payload_perf;
mod agent_exit;
mod hooks;
mod mail;
mod onboarding;
mod onboarding_form;
mod plugins;
mod project_folder_browser;
mod project_git;
mod project_instructions;
mod project_reference;
mod projects;
mod session_branches;
mod session_folder;
mod settings;
mod skills_cleanup;
mod skills_disclosure;
mod skills_save;
mod wallpaper_writes;
mod wallpapers;
mod workspace;
// Test-free files shared with other E2E binaries.
#[path = "support/token_cache_support.rs"]
mod token_cache_support;
#[path = "support/wal.rs"]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
mod wal;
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
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
mod project_workspace {
    pub(crate) mod stub;
}
