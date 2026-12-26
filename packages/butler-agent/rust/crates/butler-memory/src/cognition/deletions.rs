//! Holds back background model work that reads remembered text while a
//! permanent deletion is unfinished.

use parking_lot::Mutex;
use tokio::sync::{Notify, futures::Notified};
use tokio_util::sync::CancellationToken;

/// The gate between accepted deletions and background model work. It starts
/// held: receipts may be left from an earlier process.
pub struct UnfinishedDeletions {
    state: Mutex<State>,
    settled: Notify,
    opened: Notify,
}

struct State {
    /// Counts accepted deletions, so that an older report cannot open the gate.
    epoch: u64,
    held: bool,
    next_work: u64,
    running: Vec<(u64, CancellationToken)>,
}

/// One piece of admitted work; its token is cancelled by the next deletion.
pub struct Work<'a> {
    gate: &'a UnfinishedDeletions,
    id: u64,
    token: CancellationToken,
}

impl Default for UnfinishedDeletions {
    fn default() -> Self {
        Self {
            state: Mutex::new(State {
                epoch: 0,
                held: true,
                next_work: 0,
                running: Vec::new(),
            }),
            settled: Notify::new(),
            opened: Notify::new(),
        }
    }
}

impl UnfinishedDeletions {
    /// A deletion was accepted: holds new work and cancels what runs.
    pub fn accepted(&self) {
        let mut state = self.state.lock();
        state.epoch += 1;
        state.held = true;
        for (_, token) in state.running.drain(..) {
            token.cancel();
        }
    }

    /// Read before looking for unfinished deletions, for [`Self::finished`].
    pub fn epoch(&self) -> u64 {
        self.state.lock().epoch
    }

    /// No deletion accepted up to `epoch` is unfinished. Ignored when another
    /// was accepted since.
    pub fn finished(&self, epoch: u64) {
        let was_held = {
            let mut state = self.state.lock();
            if state.epoch != epoch {
                return;
            }
            std::mem::replace(&mut state.held, false)
        };
        self.settled.notify_waiters();
        if was_held {
            self.opened.notify_waiters();
        }
        super::signal_memory_work();
    }

    /// Whether work is held back now.
    pub fn held(&self) -> bool {
        self.state.lock().held
    }

    /// Resolves when the gate next goes from held to open.
    pub fn opened(&self) -> Notified<'_> {
        self.opened.notified()
    }

    /// Admits work under a child of `outer`; `None` while held.
    pub fn try_begin(&self, outer: &CancellationToken) -> Option<Work<'_>> {
        let mut state = self.state.lock();
        if state.held {
            return None;
        }
        state.next_work += 1;
        let (id, token) = (state.next_work, outer.child_token());
        state.running.push((id, token.clone()));
        Some(Work {
            gate: self,
            id,
            token,
        })
    }

    /// Waits until work is admitted; `None` once `outer` is cancelled.
    pub async fn begin(&self, outer: &CancellationToken) -> Option<Work<'_>> {
        while !outer.is_cancelled() {
            let settled = self.settled.notified();
            tokio::pin!(settled);
            // Registered before the check, so that no report is missed.
            settled.as_mut().enable();
            if let Some(work) = self.try_begin(outer) {
                return Some(work);
            }
            tokio::select! {
                () = outer.cancelled() => {}
                () = settled => {}
            }
        }
        None
    }
}

impl Work<'_> {
    /// Cancelled by the next accepted deletion, or with the outer token.
    pub fn token(&self) -> &CancellationToken {
        &self.token
    }
}

impl Drop for Work<'_> {
    fn drop(&mut self) {
        self.gate
            .state
            .lock()
            .running
            .retain(|(id, _)| *id != self.id);
    }
}
