//! The active generation's stores, the queue, maintenance and the writer lock,
//! gathered into one [`MemoryHealthReport`].

use std::{
    fs::{self, File},
    io::{BufRead, BufReader},
    path::Path,
};

use rusqlite::OpenFlags;

use crate::cognition::{CognitionPathEnvironment, CognitionResult};
use crate::coordination::{CognitionWriteCoordinator, ConsolidationLockState};

use super::maintenance::MaintenanceState;
use super::report::{HealthDimensions, HealthSummary, ServingHealth, WriterGate};
use super::{MaintenanceStatus, MemoryHealthReport, error, maintenance};
use crate::cognition::CognitionCode;
use crate::profile::ProfileCoverageHealth;
mod files;
use files::{count_jsonl, count_sqlite_rows, memory_model_off, scan_files};

const STALE_AFTER_MS: i64 = 7 * 24 * 60 * 60 * 1_000;
#[derive(Default)]
struct FileStats {
    count: usize,
    newest_mtime_ms: Option<i64>,
}

struct VectorStats {
    count: Option<f64>,
}

/// Counts and times of the active generation; zero while none is published.
struct StoreCounts {
    hot_cache_files: usize,
    rule_files: usize,
    transcript_files: usize,
    task_memory_entries: usize,
    project_capsules: usize,
    newest_project_capsule_ms: Option<i64>,
    queue_backlog: usize,
    dead_letter_count: usize,
    vector_stats: VectorStats,
    memory_chunks: i64,
    graph_entities: i64,
    graph_edges: i64,
    graph_mentions: i64,
    newest_hot_cache_ms: Option<i64>,
    ingestion_lag_ms: Option<i64>,
    stale: bool,
}

/// The whole report: the active generation's stores, maintenance, the writer lock
/// and the serving generation (with the profile coverage, when given).
pub(super) fn read(
    data_root: &Path,
    paths: &CognitionPathEnvironment,
    coordinator: &CognitionWriteCoordinator,
    now: i64,
    profile: Option<&ProfileCoverageHealth>,
) -> CognitionResult<MemoryHealthReport> {
    let serving = super::serving::read(data_root, paths, now, profile);
    let stores = StoreCounts::read(data_root, paths, now, &serving)?;
    let maintenance =
        maintenance::read(&paths.cognition_root(data_root).join("consolidation"), now)?;
    let mut diagnostics = diagnostics(&stores, &maintenance);
    let gate = writer_gate(coordinator, &paths.consolidation_lock(data_root));
    let failed_vectors = serving.stages.node_vectors.failed + serving.stages.episode_vectors.failed;
    if let Some(count) = serving.memories_without_vectors.filter(|count| *count > 0) {
        let status = if memory_model_off(&data_root.join("butler.config.json")) {
            // Text recall serves them; they are embedded only if the model is turned on.
            "memory model off, embedded if turned on".to_owned()
        } else if failed_vectors == 0 {
            "pending batch embedding, will be embedded later".to_owned()
        } else {
            format!("{failed_vectors} failed; remaining pending batch embedding")
        };
        diagnostics.push(format!(
            "{count} memories without vectors; {status}; oldest {}",
            serving
                .oldest_vector_pending_at
                .as_deref()
                .unwrap_or("unknown")
        ));
    }
    let maintenance_status = maintenance.status;
    Ok(MemoryHealthReport {
        memory_chunks_count: stores.memory_chunks,
        vector_rows_count: stores.vector_stats.count,
        maintenance_status,
        diagnostics_count: diagnostics.len(),
        dimensions: dimensions(&stores, &maintenance, &serving, &gate),
        metric_status: if maintenance_status == MaintenanceStatus::Failed {
            "error"
        } else {
            "ok"
        },
        summary: summary(&stores, maintenance, serving, gate, diagnostics),
    })
}

impl StoreCounts {
    fn read(
        data_root: &Path,
        paths: &CognitionPathEnvironment,
        now: i64,
        serving: &ServingHealth,
    ) -> CognitionResult<Self> {
        let memory_root = paths.memory_root(data_root);
        let generation = crate::cognition::resolve_active_generation(data_root, paths)
            .ok()
            .filter(|handle| {
                serving.available
                    && serving.generation_id.as_deref() == Some(handle.generation_id.as_str())
            });
        let rules = scan_files(&memory_root.join("rules"), ".md", Some("INDEX.md"))?;
        let transcripts = scan_files(&data_root.join("transcripts"), ".jsonl", None)?;
        let task_entries = scan_files(&memory_root.join("tasks"), ".md", None)?;
        let (hot, hot_topics, projects) = match &generation {
            Some(handle) => (
                scan_files(&handle.root.join("hot"), ".md", None)?,
                scan_files(&handle.root.join("hot/topics"), ".md", None)?,
                scan_files(&handle.root.join("hot/projects"), ".md", None)?,
            ),
            None => Default::default(),
        };
        let rows = |table: &'static str| {
            generation
                .as_ref()
                .map_or(0, |handle| count_sqlite_rows(&handle.graph_path, table))
        };
        let newest_hot_cache_ms = max_option(hot.newest_mtime_ms, hot_topics.newest_mtime_ms);
        Ok(Self {
            hot_cache_files: hot.count + hot_topics.count,
            rule_files: rules.count,
            transcript_files: transcripts.count,
            task_memory_entries: task_entries.count,
            project_capsules: projects.count,
            newest_project_capsule_ms: projects.newest_mtime_ms,
            queue_backlog: count_jsonl(&memory_root.join("queue/sync.jsonl")),
            dead_letter_count: count_jsonl(&memory_root.join("queue/dead-letter.jsonl")),
            vector_stats: VectorStats {
                count: generation.as_ref().map(|_| {
                    (serving.stages.episode_vectors.complete + serving.stages.node_vectors.complete)
                        as f64
                }),
            },
            memory_chunks: rows("memory_chunks"),
            graph_entities: rows("memory_nodes"),
            graph_edges: rows("edges"),
            graph_mentions: rows("memory_evidence"),
            newest_hot_cache_ms,
            ingestion_lag_ms: generation.as_ref().and(serving.oldest_pending_age_ms),
            stale: newest_hot_cache_ms
                .is_none_or(|updated| now.saturating_sub(updated) > STALE_AFTER_MS),
        })
    }
}

/// Human-readable problems, in the source's order.
fn diagnostics(stores: &StoreCounts, maintenance: &MaintenanceState) -> Vec<String> {
    let mut diagnostics = Vec::new();
    if stores.stale {
        diagnostics.push("hot cache is stale or missing".into());
    }
    if stores.queue_backlog > 0 {
        diagnostics.push(format!(
            "{} memory sync request(s) are queued",
            stores.queue_backlog
        ));
    }
    if stores.dead_letter_count > 0 {
        diagnostics.push(format!(
            "{} memory sync request(s) are in dead-letter",
            stores.dead_letter_count
        ));
    }
    if stores.vector_stats.count.is_none() {
        diagnostics.push("vector row count is unavailable until the first successful index".into());
    }
    if stores.graph_entities == 0 && stores.graph_edges == 0 && stores.graph_mentions == 0 {
        diagnostics.push("graph memory has no indexed associations yet".into());
    }
    if let Some(lag) = stores.ingestion_lag_ms.filter(|lag| *lag > 60 * 60 * 1_000) {
        let minutes = butler_core::json::saturating_i64((lag as f64 / 60_000.0).round());
        diagnostics.push(format!("memory ingestion lag is {minutes} minute(s)"));
    }
    diagnostics.extend(maintenance.diagnostics.iter().cloned());
    diagnostics
}

/// The consolidation lock as the coordinator inspects it (unavailable when
/// inspection fails).
fn writer_gate(coordinator: &CognitionWriteCoordinator, lock_path: &Path) -> WriterGate {
    match coordinator.inspect(lock_path) {
        Ok(inspection) => WriterGate {
            state: lock_state_name(inspection.state),
            pid: inspection.pid,
            owner: inspection.owner,
            last_observed_owner: inspection.last_observed_owner,
            coordinator_path: inspection.coordinator_path,
            reason: inspection.reason,
        },
        Err(_) => WriterGate {
            state: "unavailable",
            pid: None,
            owner: None,
            last_observed_owner: None,
            coordinator_path: std::path::PathBuf::from(format!(
                "{}.coord.sqlite",
                lock_path.display()
            )),
            reason: Some("coordinator_unavailable"),
        },
    }
}

fn dimensions(
    stores: &StoreCounts,
    maintenance: &MaintenanceState,
    serving: &ServingHealth,
    gate: &WriterGate,
) -> HealthDimensions {
    HealthDimensions {
        hot_cache_files_count: stores.hot_cache_files,
        rule_files_count: stores.rule_files,
        queue_backlog_count: stores.queue_backlog,
        dead_letter_count: stores.dead_letter_count,
        transcript_files_count: stores.transcript_files,
        task_memory_entries_count: stores.task_memory_entries,
        project_capsules_count: stores.project_capsules,
        missing_project_capsules_count: 0,
        vector_rows_count: stores.vector_stats.count,
        memory_chunks_count: stores.memory_chunks,
        graph_entities_count: stores.graph_entities,
        graph_edges_count: stores.graph_edges,
        graph_mentions_count: stores.graph_mentions,
        ingestion_lag_ms: stores.ingestion_lag_ms,
        stale: stores.stale,
        maintenance_failed_phases_count: maintenance.failed_phases.len(),
        serving_available: serving.available,
        eligible_sources_count: serving.sources.eligible,
        registered_sources_count: serving.sources.registered,
        unknown_origin_excluded_count: serving.sources.unknown_origin_excluded,
        source_coverage_percent: serving.sources.coverage_percent,
        oldest_pending_age_ms: serving.oldest_pending_age_ms,
        source_resolution_failures_count: serving.source_resolution_failures,
        embedding_version_mismatch_count: serving.embedding_version_mismatch,
        cache_stale_entries_count: serving.cache.stale_entries,
        cache_evicted_entries_count: serving.cache.evicted_entries,
        profile_processed_windows_count: serving
            .profile
            .as_ref()
            .map(|profile| profile.processed_windows),
        profile_pending_windows_count: serving
            .profile
            .as_ref()
            .map(|profile| profile.pending_windows),
        maintenance_last_run_at: maintenance.last_run_at.clone(),
        maintenance_failed_phases: maintenance.failed_phases.clone(),
        writer_gate_status: gate.state,
        writer_gate_reason: gate.reason,
    }
}

fn summary(
    stores: &StoreCounts,
    maintenance: MaintenanceState,
    serving: ServingHealth,
    gate: WriterGate,
    diagnostics: Vec<String>,
) -> HealthSummary {
    let to_iso = |time: Option<i64>| {
        time.and_then(|ms| {
            chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms)
                .map(|value| value.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        })
    };
    HealthSummary {
        serving,
        writer_gate: gate,
        hot_cache_files: stores.hot_cache_files,
        rule_files: stores.rule_files,
        queue_backlog: stores.queue_backlog,
        dead_letter_count: stores.dead_letter_count,
        transcript_files: stores.transcript_files,
        task_memory_entries: stores.task_memory_entries,
        project_capsules: stores.project_capsules,
        missing_project_capsules: 0,
        newest_project_capsule_at: to_iso(stores.newest_project_capsule_ms),
        project_refresh_failure_count: 0,
        latest_project_refresh_failure_at: None,
        vector_row_count: stores.vector_stats.count,
        memory_chunk_count: stores.memory_chunks,
        graph_entity_count: stores.graph_entities,
        graph_edge_count: stores.graph_edges,
        graph_mention_count: stores.graph_mentions,
        ingestion_lag_ms: stores.ingestion_lag_ms,
        newest_hot_cache_at: to_iso(stores.newest_hot_cache_ms),
        maintenance_status: maintenance.status.as_str(),
        maintenance_last_run_at: maintenance.last_run_at,
        maintenance_failed_phases: maintenance.failed_phases,
        stale: stores.stale,
        diagnostics,
    }
}

fn max_option(left: Option<i64>, right: Option<i64>) -> Option<i64> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left.max(right)),
        (Some(value), None) | (None, Some(value)) => Some(value),
        (None, None) => None,
    }
}

fn lock_state_name(state: ConsolidationLockState) -> &'static str {
    match state {
        ConsolidationLockState::Free => "free",
        ConsolidationLockState::InitializationAvailable => "initialization_available",
        ConsolidationLockState::Held => "held",
        ConsolidationLockState::Busy => "busy",
        ConsolidationLockState::LegacyBlocked => "legacy_blocked",
        ConsolidationLockState::Unavailable => "unavailable",
    }
}
