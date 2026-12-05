mod collect;
mod digest;
mod model;
mod owner;
mod prompts;
mod stage1;
mod stage2;
mod tools;

use std::{
    error::Error,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use butler_memory::{
    cognition::{
        CognitionPathEnvironment, CognitionResult, CountsFile, Experiment, FeedbackStore,
        LessonDigest, NightCount,
    },
    profile::ProfileService,
};
use butler_models::models::ModelProvider;
use serde_json::Value;
use tokio::{sync::Notify, task::spawn_blocking};
use tokio_util::sync::CancellationToken;

use crate::host::{DateParser, HostError, build_info};

use self::model::{ModelCaller, Tally};
use super::daily_schedule::iso_at;

const CALLS_PER_NIGHT: u32 = 8;
const NIGHT_TIMEOUT: Duration = Duration::from_mins(15);
const COUNTS_KEPT: usize = 400;

pub(in crate::host) struct FeedbackLoop {
    data_root: PathBuf,
    paths: CognitionPathEnvironment,
    profile: Arc<ProfileService>,
    provider: Arc<ModelProvider>,
    date_parser: Arc<DateParser>,
    signal: Option<Arc<Notify>>,
    lock: Arc<Mutex<()>>,
}

pub(in crate::host) struct DayRange {
    pub day: String,
    pub from: String,
    pub to: String,
}

impl FeedbackLoop {
    pub(super) fn new(
        owners: &super::daily::DailyCognitionOwners,
        signal: Option<Arc<Notify>>,
    ) -> Self {
        Self {
            data_root: owners.data_root.clone(),
            paths: owners.paths.clone(),
            profile: owners.profile.clone(),
            provider: owners.provider.clone(),
            date_parser: owners.date_parser.clone(),
            signal,
            lock: Arc::new(Mutex::new(())),
        }
    }

    pub(in crate::host) async fn digest(&self) -> Option<LessonDigest> {
        let data_root = self.data_root.clone();
        let paths = self.paths.clone();
        let result = spawn_blocking(move || {
            if !enabled(&data_root).0 {
                return Ok(None);
            }
            match FeedbackStore::open(&data_root, &paths)? {
                Some(store) => store.read_json("digest.json"),
                None => Ok(None),
            }
        })
        .await;
        match result {
            Ok(Ok(digest)) => digest,
            Ok(Err(error)) => {
                butler_core::diagnostic!("{}", error.code());
                None
            }
            Err(_) => {
                butler_core::diagnostic!("memory_feedback_failed");
                None
            }
        }
    }

    pub(in crate::host) async fn night(&self, started_ms: i64, cancellation: &CancellationToken) {
        let data_root = self.data_root.clone();
        let paths = self.paths.clone();
        let loaded = spawn_blocking(move || {
            let (enabled, split) = enabled(&data_root);
            if !enabled {
                return None;
            }
            let store = match FeedbackStore::open(&data_root, &paths) {
                Ok(Some(store)) => store,
                Ok(None) => {
                    butler_core::diagnostic!("[feedback] skipped:locked");
                    return None;
                }
                Err(error) => {
                    butler_core::diagnostic!("[feedback] {}", error.code());
                    return None;
                }
            };
            match store.read_json::<CountsFile>("counts.json") {
                Ok(counts) => Some((store, counts.unwrap_or_default(), split)),
                Err(error) => {
                    butler_core::diagnostic!("[feedback] {}", error.code());
                    None
                }
            }
        })
        .await;
        let (store, counts, split) = match loaded {
            Ok(Some(loaded)) => loaded,
            Ok(None) => return,
            Err(error) => {
                butler_core::diagnostic!("[feedback] {error}");
                return;
            }
        };
        let version = build_info::current().version;
        let ts = iso_at(started_ms);
        let day = DayRange::before(&self.date_parser, started_ms)
            .map(|range| range.day)
            .unwrap_or_else(|_| {
                self.date_parser
                    .local_day_and_minute(started_ms)
                    .map(|(day, _)| day)
                    .unwrap_or_default()
            });
        let mut tally = Tally::new(CALLS_PER_NIGHT);
        let status = if backoff(&counts, version) {
            "skipped:backoff".into()
        } else {
            let outcome = tokio::time::timeout(
                NIGHT_TIMEOUT,
                self.run(&store, started_ms, split, &mut tally, cancellation),
            )
            .await;
            match outcome {
                Ok(Ok(None)) => "ok".into(),
                Ok(Ok(Some(code))) => format!("failed:{code}"),
                Ok(Err(error)) => format!("failed:{}", error.message()),
                Err(_) => "failed:timeout".into(),
            }
        };
        if !cancellation.is_cancelled() {
            record(store, counts, tally.entry(&day, &ts, version, status)).await;
        }
    }

    async fn run(
        &self,
        store: &FeedbackStore,
        started_ms: i64,
        split: bool,
        tally: &mut Tally,
        cancellation: &CancellationToken,
    ) -> Result<Option<&'static str>, HostError> {
        let day = DayRange::before(&self.date_parser, started_ms)?;
        let now = iso_at(started_ms);
        let (experiment_store, started) = (store.clone(), now.clone());
        let experiment =
            spawn_blocking(move || read_or_create_experiment(&experiment_store, &started))
                .await
                .map_err(failure)?
                .map_err(failure)?;
        let model = self.profile.read_extractor_model().await.map_err(failure)?;
        let caller = ModelCaller {
            provider: &self.provider,
            model: &model,
            data_root: &self.data_root,
            cancellation,
        };
        let first = stage1::stage1(store, &self.data_root, &day, &caller, tally).await?;
        let second =
            stage2::stage2(store, &experiment, split, &now, &caller, tally, &self.lock).await?;
        let store = store.clone();
        let parser = self.date_parser.clone();
        let signal = self.signal.clone();
        let lock = self.lock.clone();
        spawn_blocking(move || {
            if second.is_none() {
                let announced = {
                    let _guard = lock.lock().map_err(|_| "feedback_lock_failed")?;
                    digest::announce(&store, &day.day, &now)
                };
                match announced {
                    Ok(true) => {
                        if let Some(signal) = signal {
                            signal.notify_one();
                        }
                    }
                    Ok(false) => {}
                    Err(error) => butler_core::diagnostic!("{}", error.code()),
                }
            }
            stage2::prune_work(&store, &parser, started_ms)
        })
        .await
        .map_err(failure)??;
        Ok(first.or(second))
    }
}

impl DayRange {
    pub(in crate::host) fn before(parser: &DateParser, at_ms: i64) -> Result<Self, HostError> {
        let (today, _) = parser.local_day_and_minute(at_ms).map_err(failure)?;
        let to_ms = parser
            .parse(&format!("{today}T00:00:00"))
            .ok_or("feedback_day_invalid")?;
        let (day, _) = parser.local_day_and_minute(to_ms - 1).map_err(failure)?;
        let from_ms = parser
            .parse(&format!("{day}T00:00:00"))
            .ok_or("feedback_day_invalid")?;
        Ok(Self {
            day,
            from: iso_at(from_ms),
            to: iso_at(to_ms),
        })
    }
}

pub(in crate::host) fn enabled(data_root: &Path) -> (bool, bool) {
    let raw = std::fs::read(data_root.join("butler.config.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .unwrap_or(Value::Null);
    (
        raw.pointer("/cognition/feedbackLoop/enabled") != Some(&Value::Bool(false)),
        raw.pointer("/cognition/feedbackLoop/split") == Some(&Value::Bool(true)),
    )
}

fn backoff(counts: &CountsFile, version: &str) -> bool {
    let failures = counts
        .nights
        .iter()
        .rev()
        .filter(|entry| entry.version == version && !entry.status.starts_with("skipped:"))
        .take(3)
        .take_while(|entry| entry.status.starts_with("failed:"));
    failures.count() == 3
}

async fn record(store: FeedbackStore, mut counts: CountsFile, entry: NightCount) {
    counts.nights.push(entry);
    let drop = counts.nights.len().saturating_sub(COUNTS_KEPT);
    counts.nights.drain(..drop);
    match spawn_blocking(move || store.write_json("counts.json", &counts)).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => butler_core::diagnostic!("[feedback] {}", error.code()),
        Err(error) => butler_core::diagnostic!("[feedback] {error}"),
    }
}

fn read_or_create_experiment(store: &FeedbackStore, now: &str) -> CognitionResult<Experiment> {
    if let Some(experiment) = store.read_json("experiment.json")? {
        return Ok(experiment);
    }
    let experiment = Experiment {
        v: 1,
        seed: uuid::Uuid::new_v4().simple().to_string(),
        started: now.into(),
    };
    store.write_json("experiment.json", &experiment)?;
    Ok(experiment)
}

fn failure(error: impl Error + Send + Sync + 'static) -> HostError {
    HostError::new("feedback_loop_failed").with_source(error)
}
