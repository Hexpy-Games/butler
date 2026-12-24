#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test crate HTTP drivers"
)]
//! E2E scenarios of the install domain (one test binary per domain; see Cargo.toml).
mod btcc_shipped_upgrade;
mod cassette_lint;
mod error_library;
mod harness_hygiene;
mod install_app;
mod install_hardening;
mod install_lifecycle;
mod install_safety;
mod install_support;
mod install_systemd;
mod install_versions;
mod install_zip;
mod installed_preview;
mod legacy_import;
mod mac_app_update;
mod migration;
mod native_worker_ownership;
mod sandbox_installation;
mod update_channels;
mod update_discovery;
mod update_progress;
mod updates;
mod wall_clock_budget;
// Test-free files shared with other E2E binaries.
#[path = "support/outbound_http_support.rs"]
mod outbound_http_support;
