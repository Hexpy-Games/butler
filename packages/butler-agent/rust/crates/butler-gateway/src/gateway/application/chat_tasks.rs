//! An owner's background tasks, each cancellable with its chat.
use std::{future::Future, sync::Arc};

use parking_lot::Mutex;
use tokio_util::{sync::CancellationToken, task::TaskTracker};

#[derive(Clone, Default)]
pub(super) struct ChatTasks {
    tasks: TaskTracker,
    cancellation: CancellationToken,
    running: Arc<Mutex<Vec<(String, CancellationToken)>>>,
}

impl ChatTasks {
    /// Runs `work`, which has to end once its token is cancelled.
    pub(super) fn spawn<F>(&self, chat: &str, work: impl FnOnce(CancellationToken) -> F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let token = self.cancellation.child_token();
        self.running.lock().push((chat.to_owned(), token.clone()));
        let running = self.running.clone();
        let work = work(token.clone());
        self.tasks.spawn(async move {
            work.await;
            // Only ended tasks hold a cancelled token.
            token.cancel();
            running.lock().retain(|(_, token)| !token.is_cancelled());
        });
    }

    pub(super) fn cancel(&self, chat: &str) {
        for (owner, token) in self.running.lock().iter() {
            if owner == chat {
                token.cancel();
            }
        }
    }

    pub(super) async fn close(&self) {
        self.cancellation.cancel();
        self.tasks.close();
        self.tasks.wait().await;
    }
}
