//! File-only App uploads, downloads, project originals, and outbound artifacts.

mod classify;
mod materialize;
mod names;
mod path;
mod snapshot;
#[cfg(test)]
mod tests;
mod upload;

pub(in crate::gateway) use names::media_mime;

use parking_lot::Mutex;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use bytes::Bytes;
use tokio::sync::{Semaphore, oneshot};
use tokio_util::task::TaskTracker;

use super::{
    AppArtifactMaterializer, AppFileWrite, AppIdentityClock, AppMessageFileSnapshot,
    AppMessageFileStorage, ApplicationFuture, ArtifactMaterializationRequest,
    GatewayApplicationError, MaterializedResponderFile,
};

/// App SQLite remains with AppApplication; this owner holds only bounded file jobs.
pub struct AppMessageFiles {
    data_root: PathBuf,
    root: PathBuf,
    clock: Arc<dyn AppIdentityClock>,
    permits: Arc<Semaphore>,
    jobs: TaskTracker,
    closing: Arc<Mutex<bool>>,
}

impl AppMessageFiles {
    pub fn new(data_root: &Path, clock: Arc<dyn AppIdentityClock>) -> Self {
        Self {
            data_root: data_root.to_path_buf(),
            root: data_root.join(butler_platform::data_paths::MESSAGE_FILES),
            clock,
            permits: Arc::new(Semaphore::new(2)),
            jobs: TaskTracker::new(),
            closing: Arc::new(Mutex::new(false)),
        }
    }

    pub async fn close(&self) -> Result<(), GatewayApplicationError> {
        {
            let mut closing = self.closing.lock();
            *closing = true;
            self.permits.close();
            self.jobs.close();
        }
        self.jobs.wait().await;
        Ok(())
    }

    /// Persist one admitted project original using the same bounded file lane.
    /// AppApplication inserts the returned metadata in its existing SQLite owner.
    pub fn snapshot_source(
        &self,
        name: String,
        body: String,
    ) -> ApplicationFuture<MaterializedResponderFile> {
        self.run_file_job(move |root, clock| snapshot::write(root, clock, &name, &body))
    }

    fn run_file_job<T: Send + 'static>(
        &self,
        operation: impl FnOnce(
            &std::path::Path,
            &dyn AppIdentityClock,
        ) -> Result<T, GatewayApplicationError>
        + Send
        + 'static,
    ) -> ApplicationFuture<T> {
        let permits = Arc::clone(&self.permits);
        let jobs = self.jobs.clone();
        let root = self.root.clone();
        let clock = Arc::clone(&self.clock);
        let closing = Arc::clone(&self.closing);
        Box::pin(async move {
            let permit = permits
                .acquire_owned()
                .await
                .map_err(GatewayApplicationError::internal_from)?;
            let (send, receive) = oneshot::channel();
            // Close and registration share a lock; caller cancellation cannot
            // detach file writes from the runtime's shutdown sequence.
            {
                let closing = closing.lock();
                if *closing {
                    return Err(GatewayApplicationError::internal());
                }
                jobs.spawn(async move {
                    let result = tokio::task::spawn_blocking(move || {
                        let _permit = permit;
                        operation(&root, clock.as_ref())
                    })
                    .await
                    .map_err(GatewayApplicationError::internal_from)
                    .and_then(|result| result);
                    let _ = send.send(result);
                });
            }
            receive
                .await
                .map_err(GatewayApplicationError::internal_from)?
        })
    }
}

impl AppArtifactMaterializer for AppMessageFiles {
    fn materialize(
        &self,
        request: ArtifactMaterializationRequest,
    ) -> ApplicationFuture<Vec<MaterializedResponderFile>> {
        let data = self.data_root.clone();
        self.run_file_job(move |root, clock| {
            Ok(materialize::run(root, &data, clock, &request)?.files)
        })
    }
    fn materialize_with_limitations(
        &self,
        request: ArtifactMaterializationRequest,
    ) -> ApplicationFuture<crate::gateway::ArtifactMaterializationResult> {
        let data = self.data_root.clone();
        self.run_file_job(move |root, clock| materialize::run(root, &data, clock, &request))
    }
}

impl AppMessageFileStorage for AppMessageFiles {
    fn remove_original(&self, id: String) -> ApplicationFuture<()> {
        self.run_file_job(move |root, _| upload::remove(root, &id))
    }
    fn replace_browser_still(
        &self,
        file: AppMessageFileSnapshot,
        bytes: Bytes,
        name: String,
    ) -> ApplicationFuture<MaterializedResponderFile> {
        self.run_file_job(move |root, _| upload::replace_still(root, file, &bytes, name))
    }
    fn write_upload(&self, input: AppFileWrite) -> ApplicationFuture<MaterializedResponderFile> {
        self.run_file_job(move |root, clock| upload::write(root, clock, input))
    }

    fn prepare_uploaded(&self, file: AppMessageFileSnapshot) -> ApplicationFuture<()> {
        self.run_file_job(move |root, _| upload::prepare(root, &file))
    }

    fn open_original(
        &self,
        file: AppMessageFileSnapshot,
    ) -> ApplicationFuture<(std::fs::File, u64)> {
        self.run_file_job(move |root, _| upload::open(root, &file))
    }
}
