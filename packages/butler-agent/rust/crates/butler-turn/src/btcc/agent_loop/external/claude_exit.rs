//! Claude processes that have answered and are still exiting. Claude writes its
//! session file and sends its usage statistics after the result line, so the
//! turn ends without waiting and the session's next launch waits instead.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use tokio::io::{BufReader, Lines};
use tokio::process::{Child, ChildStdout};
use tokio::sync::watch;

/// Shorter than the service's stop grace, so a stop never forces an exit while
/// one of these processes is still allowed to run.
const RESULT_EXIT_GRACE: Duration = Duration::from_secs(5);

/// The exiting process of each Butler session. A receiver closes once its
/// process is gone.
#[derive(Default)]
pub(super) struct ClaudeExits(Arc<Mutex<HashMap<String, watch::Receiver<()>>>>);

impl ClaudeExits {
    /// Gives a process whose stdin is closed the grace period to exit, then
    /// kills it. Stdout stays open meanwhile, so a late write cannot break it.
    /// Dropping the runtime drops the child, which kills it (`kill_on_drop`).
    pub(super) fn reap(
        &self,
        session_id: &str,
        mut child: Child,
        stdout: Lines<BufReader<ChildStdout>>,
    ) {
        let (running, exited) = watch::channel(());
        let session_id = session_id.to_owned();
        self.0.lock().insert(session_id.clone(), exited.clone());
        let exits = self.0.clone();
        tokio::spawn(async move {
            if tokio::time::timeout(RESULT_EXIT_GRACE, child.wait())
                .await
                .is_err()
            {
                let _ = child.start_kill();
                let _ = child.wait().await;
            }
            drop(stdout);
            let mut exits = exits.lock();
            if exits
                .get(&session_id)
                .is_some_and(|entry| entry.same_channel(&exited))
            {
                exits.remove(&session_id);
            }
            drop(running);
        });
    }

    /// Returns once the session has no process left from an earlier turn.
    pub(super) async fn gone(&self, session_id: &str) {
        let exited = self.0.lock().get(session_id).cloned();
        if let Some(mut exited) = exited {
            // Nothing is ever sent: this returns when the sender is dropped.
            let _ = exited.changed().await;
        }
    }
}
