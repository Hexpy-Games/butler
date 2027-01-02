#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test crate HTTP drivers"
)]
//! E2E scenarios of the runtime domain (one test binary per domain; see Cargo.toml).
mod app_admission_history;
mod app_db_schema;
mod app_state;
mod automation;
mod btcc_corrupt_startup;
mod btcc_cutover;
mod btcc_history;
mod btcc_startup_integrity;
mod conversation_background;
mod durable_configuration;
mod durable_files;
mod idle_resources;
mod lifecycle;
mod lifecycle_intent;
mod logs_request_completion;
mod metric_retention;
mod model_edit;
mod monitoring_history;
mod outbox_identity;
mod output_blob_index;
mod output_owner_crash;
mod output_transfer_pending;
mod perf_turn;
mod permanent_turn_error;
mod projection_backlog;
mod projection_settlement;
mod queue_admission_shutdown;
#[cfg(debug_assertions)]
mod queue_claim_crash;
mod queue_notifications;
mod queue_pause;
mod queue_retention;
mod queue_send_now;
mod queue_shutdown;
mod recovery;
mod schedule_after_stop;
mod schedule_calendar;
mod schedule_chat;
mod schedule_handoff;
mod schedule_model;
mod schedule_replay_after_hold;
mod schedule_runs_page;
mod schedule_silent;
mod schedule_sleep_wake;
mod schedule_store;
mod schedule_wake_catchup;
mod schedules;
mod service_diagnostics;
mod service_stop;
mod service_supervision;
mod session_reads;
mod shutdown_order;
mod shutdown_wal;
mod startup_port;
mod startup_readiness;
mod stop_after_answer;
mod stop_record_order;
mod storage_concurrency;
mod storage_concurrency_support;
mod storage_correction;
mod storage_resilience;
mod stream_orders;
mod streaming;
mod structured_logs;
mod structured_output;
mod supervisor_ownership;
mod trace_spans;
mod turn;
mod turn_faults;
mod turn_fenced_cancel;
mod unadmitted_stop;
// Test-free files shared with other E2E binaries.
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
#[path = "support/purged.rs"]
mod purged;
#[path = "support/schedule_cassette.rs"]
mod schedule_cassette;
#[path = "support/setup_local_models_support.rs"]
mod setup_local_models_support;
#[path = "support/stop_barrier.rs"]
#[allow(
    clippy::unwrap_used,
    dead_code,
    reason = "test fixture assertions; each binary uses its own part"
)]
mod stop_barrier;
#[path = "storage_correction/seed.rs"]
mod storage_correction_seed;
#[path = "support/token_cache_support.rs"]
mod token_cache_support;
#[path = "support/token_metrics.rs"]
mod token_metrics;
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
mod app_retention {
    pub(crate) mod seed;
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
