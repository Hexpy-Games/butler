//! One-shot system facts for the retained MCP `butler_status` tool.

use std::{path::Path, time::SystemTime};

use butler_models::models;
use butler_runtime::operations;

use crate::host::service::instance as service_instance;

pub(super) async fn text(data_root: &Path) -> Result<String, crate::host::HostError> {
    let models = models::open_status_models(data_root.to_path_buf())
        .await
        .map_err(crate::host::HostError::from_error)?;
    let now_ms = SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
        * 1_000.0;
    let telemetry = operations::read_prompt_cache_telemetry(data_root, Some(now_ms - 86_400_000.0));
    let control = models.render_text(&telemetry, None);
    let counts = operations::read_mcp_task_counts(data_root);
    let hot_root = data_root.to_path_buf();
    let hot_files = tokio::task::spawn_blocking(move || hot_cache_files(&hot_root))
        .await
        .unwrap_or_default();
    let uptime_root = data_root.to_path_buf();
    let uptime = tokio::task::spawn_blocking(move || uptime(&uptime_root))
        .await
        .unwrap_or_else(|_| "unknown".into());
    Ok(format!(
        "Uptime: {}\n{}\nTasks: {} total ({} running, {} done, {} failed)\nContext: native-local session state\nHot cache: {} files",
        uptime, control, counts.total, counts.running, counts.done, counts.failed, hot_files,
    ))
}

/// Markdown files of the active generation's hot cache; zero while no
/// generation is published.
fn hot_cache_files(data_root: &Path) -> usize {
    let paths = butler_memory::cognition::CognitionPathEnvironment {
        cognition_home: std::env::var("BUTLER_COGNITION_HOME").ok(),
        memory_home: std::env::var("BUTLER_COGNITION_MEMORY_HOME").ok(),
    };
    let Ok(generation) = butler_memory::cognition::resolve_active_generation(data_root, &paths)
    else {
        return 0;
    };
    std::fs::read_dir(generation.root.join("hot")).map_or(0, |entries| {
        entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".md"))
            .count()
    })
}

fn uptime(data_root: &Path) -> String {
    let Ok(service_instance::Ownership {
        locked: true,
        record: Some(record),
    }) = service_instance::observe(data_root)
    else {
        return "unknown".into();
    };
    if record.state != "ready" || !matches!(service_instance::process_matches(&record), Ok(true)) {
        return "unknown".into();
    }
    let Some(ready_at) = record.ready_at else {
        return "unknown".into();
    };
    let Ok(started) = chrono::DateTime::parse_from_rfc3339(&ready_at) else {
        return "unknown".into();
    };
    let seconds = chrono::Utc::now()
        .signed_duration_since(started.with_timezone(&chrono::Utc))
        .num_seconds();
    if seconds < 0 {
        return "unknown".into();
    }
    let seconds = u64::try_from(seconds).unwrap_or_default();
    if seconds < 60 {
        format!("{seconds}s")
    } else {
        let hours = seconds / 3_600;
        let minutes = seconds % 3_600 / 60;
        if hours == 0 {
            format!("{minutes}m")
        } else {
            format!("{hours}h {minutes}m")
        }
    }
}
