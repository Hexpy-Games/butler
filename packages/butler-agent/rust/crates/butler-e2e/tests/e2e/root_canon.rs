#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test crate HTTP drivers"
)]
//! E2E scenarios of the canon domain (one test binary per domain; see Cargo.toml).
mod answer_blocks;
mod butler_step;
mod canon_criteria;
mod canon_git;
mod canon_github;
mod canon_handoff;
mod canon_link;
mod canon_mcp;
mod canon_online;
mod canon_plan_run;
mod canon_registration;
mod canon_repair;
mod evidence_bundle;
mod queue_order_after_stop;
mod queue_stop_origin;
mod session_delete_cleanup;
mod task_graphs;
mod work_model_api;
mod work_model_schema;
// Test-free files shared with other E2E binaries.
#[path = "support/memory_fixture.rs"]
mod memory_fixture;
#[path = "support/memory_scripts.rs"]
mod memory_scripts;
#[path = "memory/stubs.rs"]
mod memory_stubs;
#[path = "support/purged.rs"]
mod purged;
#[path = "memory_rules/support.rs"]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
mod rule_support;
#[path = "support/terminal_history.rs"]
mod terminal_history;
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
mod browser_outputs {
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
mod idle_resources {
    pub(crate) mod writes;
}
