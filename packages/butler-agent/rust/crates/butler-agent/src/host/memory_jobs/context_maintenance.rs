//! Process-owned daily context maintenance. The service starts this after readiness.

use parking_lot::Mutex;
use std::{
    fs,
    io::Write,
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use butler_memory::cognition::{CognitionPathEnvironment, prune_cycle_logs};
use butler_runtime::context::{PruneToolOutputInput, ToolOutput};
use butler_runtime::operations::MetricFiles;

use crate::host::DateParser;
use crate::host::memory_jobs::daily::DailyCognitionJobs;
use crate::host::memory_jobs::daily_schedule;

const INTERVAL: Duration = Duration::from_secs(60);
const DUE_MINUTE: u16 = 3 * 60 + 30;
const DAY_MS: f64 = 24.0 * 60.0 * 60.0 * 1_000.0;

#[cfg(feature = "e2e-fixtures")]
static CLOCK_CHECKS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
#[cfg(feature = "e2e-fixtures")]
static LAST_CLOCK_MS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

#[cfg(feature = "e2e-fixtures")]
pub(in crate::host) fn clock_probe() -> (usize, i64) {
    use std::sync::atomic::Ordering;
    (
        CLOCK_CHECKS.load(Ordering::Acquire),
        LAST_CLOCK_MS.load(Ordering::Relaxed),
    )
}

fn observed_clock(now_ms: i64) -> i64 {
    #[cfg(feature = "e2e-fixtures")]
    {
        use std::sync::atomic::Ordering;
        LAST_CLOCK_MS.store(now_ms, Ordering::Relaxed);
        CLOCK_CHECKS.fetch_add(1, Ordering::Release);
    }
    now_ms
}

pub(crate) struct ContextMaintenance {
    data_root: PathBuf,
    tool_output: ToolOutput,
    metrics: Arc<MetricFiles>,
    timezone: Arc<DateParser>,
    daily_cognition: Arc<DailyCognitionJobs>,
    cancellation: CancellationToken,
    task: Mutex<Option<JoinHandle<()>>>,
}

impl ContextMaintenance {
    /// Daily jobs stop with the service, so a run in flight at shutdown never settles.
    pub(in crate::host) fn for_cognition(
        data: &std::path::Path,
        output: &ToolOutput,
        metrics: &Arc<MetricFiles>,
        timezone: &Arc<DateParser>,
        daily: &Arc<DailyCognitionJobs>,
        shutdown: &CancellationToken,
    ) -> Arc<Self> {
        Arc::new(Self::new(
            data.to_owned(),
            output.clone(),
            metrics.clone(),
            timezone.clone(),
            daily.clone(),
            shutdown.child_token(),
        ))
    }

    pub(in crate::host) fn new(
        data_root: PathBuf,
        tool_output: ToolOutput,
        metrics: Arc<MetricFiles>,
        timezone: Arc<DateParser>,
        daily_cognition: Arc<DailyCognitionJobs>,
        cancellation: CancellationToken,
    ) -> Self {
        Self {
            data_root,
            tool_output,
            metrics,
            timezone,
            daily_cognition,
            cancellation,
            task: Mutex::new(None),
        }
    }

    pub(crate) fn start(&self) {
        let mut task = self.task.lock();
        if task.is_some() || self.cancellation.is_cancelled() {
            return;
        }
        let data_root = self.data_root.clone();
        let tool_output = self.tool_output.clone();
        let metrics = Arc::clone(&self.metrics);
        let timezone = Arc::clone(&self.timezone);
        let daily_cognition = Arc::clone(&self.daily_cognition);
        let cancellation = self.cancellation.clone();
        let mut system_wake = butler_platform::system_wake::wake_events();
        let mut schedule_changes = daily_cognition.gate.subscribe();
        *task = Some(tokio::spawn(async move {
            loop {
                if cancellation.is_cancelled() {
                    break;
                }
                // Registered before the jobs look, so that no opening is missed.
                let deletions = daily_cognition.consumer.deletions();
                let opened = deletions.opened();
                tokio::pin!(opened);
                opened.as_mut().enable();
                let now_ms = current_epoch_millis();
                match timezone.local_day_and_minute(now_ms) {
                    Ok((day, minute)) => {
                        if cancellation.is_cancelled() {
                            break;
                        }
                        if let Err(error) = run_tick(
                            &data_root,
                            &daily_cognition.paths,
                            &tool_output,
                            &metrics,
                            now_ms,
                            &day,
                            minute,
                        )
                        .await
                        {
                            butler_core::diagnostic!("[context-maintenance] {error}");
                        }
                        run_daily_jobs(
                            &data_root,
                            &daily_cognition,
                            &day,
                            minute,
                            now_ms,
                            &cancellation,
                        )
                        .await;
                    }
                    Err(error) => {
                        butler_core::diagnostic!("[context-maintenance] {}", error.code());
                    }
                }
                let deadline = now_ms.saturating_add(
                    i64::try_from(
                        super::consolidation_schedule::next_delay(
                            &timezone,
                            now_ms,
                            &daily_cognition.gate,
                        )
                        .as_millis(),
                    )
                    .unwrap_or(i64::MAX),
                );
                tokio::select! {
                    () = cancellation.cancelled() => break,
                    _ = schedule_changes.changed() => {},
                    _ = system_wake.changed() => {},
                    () = opened => {},
                    () = butler_core::wall_clock::wait_until(deadline, current_epoch_millis) => {}
                }
            }
        }));
    }

    pub(crate) async fn close(&self) {
        self.cancellation.cancel();
        let task = self.task.lock().take();
        if let Some(task) = task {
            let _ = task.await;
        }
        self.daily_cognition.gate.wait_idle().await;
    }
}

async fn run_daily_jobs(
    data_root: &std::path::Path,
    daily: &DailyCognitionJobs,
    day: &str,
    minute: u16,
    now_ms: i64,
    cancellation: &CancellationToken,
) {
    if cancellation.is_cancelled() || butler_models::models::sealed::is_enabled() {
        return;
    }
    if let Err(error) = Box::pin(daily_schedule::run_due(
        data_root,
        "session-sync",
        day,
        minute,
        now_ms,
        cancellation,
        |_, _| daily.session_sync(cancellation),
    ))
    .await
    {
        butler_core::diagnostic!("[session-sync] {error}");
    }
    if cancellation.is_cancelled() {
        return;
    }
    if let Err(error) = super::consolidation_schedule::run_due(daily, now_ms, cancellation).await {
        butler_core::diagnostic!("[consolidation-cycle] {error}");
    }
}

pub(crate) async fn run_tick(
    data_root: &std::path::Path,
    paths: &CognitionPathEnvironment,
    tool_output: &ToolOutput,
    metrics: &Arc<MetricFiles>,
    now_ms: i64,
    day: &str,
    minute: u16,
) -> Result<bool, crate::host::HostError> {
    let root = data_root.to_path_buf();
    let local_day = day.to_owned();
    let due = tokio::task::spawn_blocking(move || should_run(&root, &local_day, minute))
        .await
        .map_err(crate::host::HostError::from_error)?;
    if !due {
        return Ok(false);
    }
    let state_path = state_path(data_root);
    let result = async {
        let artifacts = tool_output
            .submit_prune(PruneToolOutputInput {
                max_age_ms: Some(30.0 * DAY_MS),
                max_bytes: Some(512.0 * 1024.0 * 1024.0),
                protected_paths: Vec::new(),
                record_telemetry: true,
            })
            .await
            .map_err(crate::host::HostError::from_error)?
            .await
            .map_err(crate::host::HostError::from_error)?
            .map_err(crate::host::HostError::from_error)?;
        let metrics = Arc::clone(metrics);
        let root = data_root.to_owned();
        let paths = paths.clone();
        let today = chrono::DateTime::from_timestamp_millis(now_ms)
            .ok_or("scheduler_intent_invalid")?
            .date_naive();
        let retained = tokio::task::spawn_blocking(move || {
            let retained = metrics
                .retain(now_ms as f64, 90.0 * DAY_MS)
                .map_err(crate::host::HostError::from_error)?;
            if let Err(error) = prune_cycle_logs(&root, &paths, today) {
                butler_core::diagnostic!("[context-maintenance] cycle logs: {}", error.code());
            }
            Ok::<_, crate::host::HostError>(retained)
        })
        .await
        .map_err(crate::host::HostError::from_error)??;
        Ok::<_, crate::host::HostError>((artifacts, retained))
    }
    .await;
    let mut state = json!({
        "lastRunDate": day,
        "lastRunAt": iso_at(now_ms),
        "status": if result.is_ok() { "ok" } else { "error" },
    });
    if let Err(error) = &result {
        state["message"] = Value::String(error.message().chars().take(500).collect());
    }
    tokio::task::spawn_blocking(move || write_state(&state_path, &state))
        .await
        .map_err(crate::host::HostError::from_error)?
        .map_err(crate::host::HostError::from_error)?;
    result.map(|(artifacts, retained)| {
        butler_core::diagnostic!(
            "[context-maintenance] artifacts scanned={} deleted={} bytesDeleted={} remainingBytes={} metrics scanned={} kept={} deleted={} parseErrors={}",
            artifacts.scanned,
            artifacts.deleted,
            artifacts.bytes_deleted,
            artifacts.remaining_bytes,
            retained.totals.scanned,
            retained.totals.kept,
            retained.totals.deleted,
            retained.totals.parse_errors,
        );
        true
    })
}

fn state_path(data_root: &std::path::Path) -> PathBuf {
    data_root
        .join(butler_platform::data_paths::SCHEDULER)
        .join("context-maintenance.json")
}

fn should_run(data_root: &std::path::Path, day: &str, minute: u16) -> bool {
    if minute < DUE_MINUTE {
        return false;
    }
    let state_path = state_path(data_root);
    if fs::read(&state_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|state| state["lastRunDate"].as_str().map(str::to_owned))
        .as_deref()
        == Some(day)
    {
        return false;
    }
    true
}

fn write_state(path: &std::path::Path, state: &Value) -> std::io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "state path has no parent")
    })?;
    butler_platform::secure_fs::create_private_dir_all(parent)?;
    let mut bytes = serde_json::to_vec_pretty(state).map_err(std::io::Error::other)?;
    bytes.push(b'\n');
    butler_platform::secure_fs::replace_private(
        path,
        |file| file.write_all(&bytes),
        std::convert::identity,
    )
}

fn current_epoch_millis() -> i64 {
    // Daily jobs and App fixtures must share the same clock in stub E2E.
    #[cfg(feature = "e2e-fixtures")]
    if std::env::var("BUTLER_E2E_TIER").as_deref() == Ok("stub")
        && let Ok(now) = chrono::DateTime::parse_from_rfc3339(
            &crate::host::app::schedule_clock::clock().now_iso(),
        )
    {
        return observed_clock(now.timestamp_millis());
    }
    observed_clock(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| {
                i64::try_from(time.as_millis()).unwrap_or(i64::MAX)
            }),
    )
}

fn iso_at(now_ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(now_ms).map_or_else(
        || "1970-01-01T00:00:00.000Z".to_owned(),
        |date| date.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
    )
}

/// The three daily jobs have only two due boundaries. No database or marker
/// probes are needed between them. Searching minute boundaries retains the
/// existing one-minute resolution through skipped or repeated DST wall times.
pub(in crate::host) fn next_tick_delay(timezone: &DateParser, now_ms: i64) -> Duration {
    let Ok((day, minute)) = timezone.local_day_and_minute(now_ms) else {
        return INTERVAL;
    };
    for offset in 1_i64..=2_880 {
        let next = (now_ms.div_euclid(60_000) + offset) * 60_000;
        let Ok((next_day, next_minute)) = timezone.local_day_and_minute(next) else {
            return INTERVAL;
        };
        if next_day != day
            || (minute < DUE_MINUTE && next_minute >= DUE_MINUTE)
            || (minute < 4 * 60 && next_minute >= 4 * 60)
        {
            return Duration::from_millis(u64::try_from(next - now_ms).unwrap_or_default());
        }
    }
    INTERVAL
}
