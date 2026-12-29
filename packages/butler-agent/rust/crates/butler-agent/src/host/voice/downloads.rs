use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use butler_log::http::{self, Purpose, RedirectPolicy};
use butler_memory::cognition::ensure_data_authority;
use butler_models::models::{LOCAL_VOICE_MODELS, LocalVoiceModel};
use serde_json::{Value, json};
use tokio::{runtime::Handle, sync::Mutex, task::JoinHandle};
use tokio_util::sync::CancellationToken;

use crate::host::embedding::worker::assets::{
    Asset, download, matches_asset, part_path, reject_symlink,
};

const SOURCE: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1";
const FAILED: &str = "voice_worker_failed";

#[derive(Default)]
pub(super) struct Slot {
    job: Mutex<Option<Job>>,
    progress: Arc<parking_lot::Mutex<Option<Progress>>>,
}

struct Job {
    cancel: CancellationToken,
    task: JoinHandle<()>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

#[derive(Clone, Copy)]
struct Progress {
    state: &'static str,
    bytes: u64,
}

struct Files {
    root: PathBuf,
    staging: PathBuf,
    model: PathBuf,
    part: PathBuf,
}

impl Files {
    fn new(data: &Path, asset: &Asset) -> Self {
        let root = data.join("cache/models/ggerganov/whisper.cpp");
        let staging = root.join(".voice-acquire");
        Self {
            model: root.join(&asset.relative),
            part: part_path(&staging, asset),
            root,
            staging,
        }
    }

    fn check(&self, data: &Path) -> Result<(), &'static str> {
        let paths = [&self.root, &self.staging, &self.model, &self.part].map(PathBuf::as_path);
        ensure_data_authority(data, &paths).map_err(|_| FAILED)?;
        for path in paths {
            reject_symlink(path).map_err(|_| FAILED)?;
        }
        Ok(())
    }

    fn ready(&self, asset: &Asset) -> bool {
        fs::symlink_metadata(&self.model)
            .is_ok_and(|meta| meta.is_file() && meta.len() == asset.bytes)
    }
}

fn manifest() -> ([Asset; LOCAL_VOICE_MODELS.len()], Vec<String>) {
    #[cfg(feature = "e2e-fixtures")]
    if let Some(fixture) =
        crate::host::faults::voice_manifest(&LOCAL_VOICE_MODELS.map(|model| model.file))
    {
        let assets = LOCAL_VOICE_MODELS.each_ref().map(|model| {
            let entry = fixture
                .assets
                .iter()
                .find(|asset| asset.relative == model.file);
            Asset {
                relative: model.file.into(),
                bytes: entry.map_or(model.bytes, |asset| asset.bytes),
                sha256: entry
                    .map_or(model.sha256, |asset| asset.sha256.as_str())
                    .into(),
            }
        });
        return (assets, fixture.sources);
    }
    (
        LOCAL_VOICE_MODELS.map(|model| Asset {
            relative: model.file.into(),
            bytes: model.bytes,
            sha256: model.sha256.into(),
        }),
        vec![SOURCE.into()],
    )
}

fn index(model_ref: &str) -> Result<usize, &'static str> {
    LOCAL_VOICE_MODELS
        .iter()
        .position(|model| model.model_ref == model_ref)
        .ok_or("voice_model_missing")
}

pub(super) fn ready_path(root: &Path, model: &LocalVoiceModel) -> Result<PathBuf, &'static str> {
    let (assets, _) = manifest();
    let asset = &assets[index(model.model_ref)?];
    let files = Files::new(root, asset);
    files.check(root)?;
    if files.ready(asset) {
        Ok(files.model)
    } else {
        Err("voice_model_missing")
    }
}

impl super::Voice {
    pub(in crate::host) async fn start(
        &self,
        root: &Path,
        model_ref: &str,
    ) -> Result<(), &'static str> {
        let index = index(model_ref)?;
        let slot = &self.slots[index];
        let mut job = slot.job.lock().await;
        if job.as_ref().is_some_and(|job| !job.task.is_finished()) {
            return Ok(());
        }
        let (assets, sources) = manifest();
        let asset = assets.into_iter().nth(index).ok_or(FAILED)?;
        let root = root.to_owned();
        let cancel = CancellationToken::new();
        let stopped = cancel.clone();
        let progress = slot.progress.clone();
        *progress.lock() = Some(Progress {
            state: "downloading",
            bytes: 0,
        });
        let runtime = Handle::current();
        let task = tokio::task::spawn_blocking(move || {
            let result = runtime.block_on(acquire(
                &root,
                &asset,
                &sources,
                &stopped,
                |state, bytes| {
                    *progress.lock() = Some(Progress { state, bytes });
                },
            ));
            let mut current = progress.lock();
            *current = if stopped.is_cancelled() || result.is_ok() {
                None
            } else {
                Some(Progress {
                    state: "failed",
                    bytes: current.map_or(0, |status| status.bytes),
                })
            };
        });
        *job = Some(Job { cancel, task });
        Ok(())
    }

    pub(in crate::host) async fn delete(
        &self,
        root: &Path,
        model_ref: &str,
    ) -> Result<bool, &'static str> {
        let index = index(model_ref)?;
        let slot = &self.slots[index];
        let mut job = slot.job.lock().await;
        if let Some(job) = job.as_mut() {
            job.cancel.cancel();
            (&mut job.task).await.map_err(|_| FAILED)?;
        }
        *job = None;
        let root = root.to_owned();
        let complete = tokio::task::spawn_blocking(move || {
            let (assets, _) = manifest();
            let files = Files::new(&root, &assets[index]);
            files.check(&root)?;
            match fs::remove_file(files.part) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(_) => return Err(FAILED),
            }
            match fs::remove_file(files.model) {
                Ok(()) => Ok(true),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
                Err(_) => Err(FAILED),
            }
        })
        .await
        .map_err(|_| FAILED)??;
        *slot.progress.lock() = None;
        Ok(complete)
    }

    pub(in crate::host) async fn status(
        &self,
        root: PathBuf,
        settings: &mut Value,
    ) -> Result<(), &'static str> {
        let progress = self.slots.each_ref().map(|slot| *slot.progress.lock());
        let statuses = tokio::task::spawn_blocking(move || {
            let (assets, _) = manifest();
            assets
                .iter()
                .zip(progress)
                .map(|(asset, progress)| {
                    let files = Files::new(&root, asset);
                    let status = if let Some(progress) = progress {
                        progress
                    } else if files.check(&root).is_err() {
                        Progress {
                            state: "missing",
                            bytes: 0,
                        }
                    } else if files.ready(asset) {
                        Progress {
                            state: "ready",
                            bytes: asset.bytes,
                        }
                    } else {
                        Progress {
                            state: "missing",
                            bytes: fs::symlink_metadata(&files.part)
                                .map_or(0, |meta| meta.len().min(asset.bytes)),
                        }
                    };
                    (asset.bytes, status)
                })
                .collect::<Vec<_>>()
        })
        .await
        .map_err(|_| FAILED)?;
        let models = settings["models"].as_array_mut().ok_or(FAILED)?;
        for (model, (bytes, progress)) in models.iter_mut().zip(statuses) {
            model["bytes"] = json!(bytes);
            model["bytes_done"] = json!(progress.bytes);
            model["state"] = json!(progress.state);
        }
        Ok(())
    }
}

async fn acquire(
    root: &Path,
    asset: &Asset,
    sources: &[String],
    cancel: &CancellationToken,
    mut progress: impl FnMut(&'static str, u64),
) -> Result<(), &'static str> {
    let files = Files::new(root, asset);
    files.check(root)?;
    if files.model.exists() {
        progress("verifying", asset.bytes);
        if matches_asset(&files.model, asset).map_err(|_| FAILED)? {
            return Ok(());
        }
        fs::remove_file(&files.model).map_err(|_| FAILED)?;
    }
    fs::create_dir_all(&files.staging).map_err(|_| FAILED)?;
    files.check(root)?;
    let client = http::external(Purpose::new("voice_download"))
        .redirect(RedirectPolicy::custom(|attempt| {
            if attempt.previous().first().is_some_and(|url| {
                url.scheme() == attempt.url().scheme()
                    && (url.scheme() == "https" || url.origin() == attempt.url().origin())
            }) && attempt.previous().len() <= 10
            {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .build()
        .map_err(|_| FAILED)?;
    let mut report = |phase: &str, bytes| {
        progress(
            if phase == "verifying" {
                "verifying"
            } else {
                "downloading"
            },
            bytes,
        );
    };
    tokio::select! {
        biased;
        () = cancel.cancelled() => return Err(FAILED),
        result = download::with_retries(&client, sources, asset, &files.part, 0, &mut report) => {
            result.map_err(|_| FAILED)?;
        }
    }
    files.check(root)?;
    fs::hard_link(&files.part, &files.model).map_err(|_| FAILED)?;
    fs::remove_file(&files.part).map_err(|_| FAILED)
}
