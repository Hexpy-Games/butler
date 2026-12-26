//! A deletion runs to its end also when the request that asked for it is gone.
use std::future::Future;

use tokio_util::task::TaskTracker;

use crate::gateway::GatewayApplicationError;

#[derive(Clone, Default)]
pub(super) struct DeletionTasks(TaskTracker);

impl DeletionTasks {
    /// Runs `work` on a task of its own and waits for it. A caller that stops
    /// waiting does not stop the work.
    pub(super) async fn run<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T, GatewayApplicationError>> + Send + 'static,
    ) -> Result<T, GatewayApplicationError> {
        if self.0.is_closed() {
            return Err(GatewayApplicationError::internal());
        }
        self.0
            .spawn(work)
            .await
            .map_err(GatewayApplicationError::internal_from)?
    }

    pub(super) async fn close(&self) {
        self.0.close();
        self.0.wait().await;
    }
}
