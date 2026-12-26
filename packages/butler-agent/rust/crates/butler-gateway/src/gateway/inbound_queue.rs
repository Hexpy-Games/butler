//! Source-compatible durable inbound queue for the standalone native owner.

mod error;
#[cfg(feature = "e2e-fixtures")]
mod fixture;
mod observers;
mod record;
mod storage;

pub use error::{InboundQueueCode, InboundQueueError};
pub use observers::{InboundSettlementListener, InboundStopListener};
pub use record::{ClaimedInboundEvent, QueuedInboundEvent};

use parking_lot::Mutex;
use std::{
    collections::{BTreeSet, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

use serde_json::{Map, Value};
use tokio::sync::Notify;

use butler_core::json::JsonDocument;

/// Turn and session routing hints of queue records.
#[derive(Debug, Default)]
pub struct InboundRoutes {
    pub turns: HashSet<String>,
    pub sessions: HashSet<String>,
    pub settled_turns: HashSet<String>,
}

#[derive(Clone, Debug)]
pub struct InboundQueue {
    root: PathBuf,
    owner_id: String,
    lane: Arc<Mutex<()>>,
    enqueue_wake: Arc<Notify>,
    settlements: Arc<observers::Observers>,
    stops: Arc<observers::StopObservers>,
}

pub(crate) type QueueResult<T> = Result<T, InboundQueueError>;

impl InboundQueue {
    async fn blocking<T: Send + 'static>(
        &self,
        operation: impl FnOnce(Self) -> QueueResult<T> + Send + 'static,
    ) -> QueueResult<T> {
        let timing = super::command_timing::CommandTiming::new("inbound_blocking");
        let queue = self.clone();
        tokio::task::spawn_blocking(move || {
            timing.mark("dequeued");
            operation(queue)
        })
        .await
        .map_err(|error| {
            InboundQueueError::new(InboundQueueCode::InboundQueueIoFailed, error.to_string())
        })?
    }

    pub async fn enqueue_async(&self, envelope: JsonDocument) -> QueueResult<QueuedInboundEvent> {
        let mut metadata = Map::new();
        capture_trace_context(&mut metadata)?;
        self.blocking(move |queue| queue.enqueue_idempotent_with_metadata(envelope, metadata))
            .await
    }

    /// Publish work already committed by a durable owner which reconstructs
    /// missing queue entries on restart. Claiming still syncs the execution
    /// lease before dispatch. Ordinary message acceptance must use enqueue_async.
    pub async fn enqueue_reconstructible_async(
        &self,
        envelope: JsonDocument,
    ) -> QueueResult<QueuedInboundEvent> {
        let mut metadata = Map::new();
        capture_trace_context(&mut metadata)?;
        self.blocking(move |queue| queue.publish(envelope, metadata, false))
            .await
    }

    pub async fn find_async(
        &self,
        envelope: JsonDocument,
    ) -> QueueResult<Option<QueuedInboundEvent>> {
        self.blocking(move |queue| queue.find_idempotent(&envelope))
            .await
    }

    /// The App claim the record of `event_id` delivers under, if it can
    /// still deliver; see `storage::delivering_claim`.
    pub async fn delivering_claim_async(
        &self,
        event_id: String,
        claim: Option<String>,
    ) -> QueueResult<Option<String>> {
        self.blocking(move |queue| {
            // The lane orders this read after any in-flight state transition.
            let _guard = queue.lane.lock();
            storage::delivering_claim(&queue.root, &event_id, claim.as_deref())
        })
        .await
    }

    pub async fn withdraw_failed_async(&self, queue_id: String) -> QueueResult<bool> {
        self.blocking(move |queue| {
            let _guard = queue.lane.lock();
            storage::withdraw_failed(&queue.root, &queue_id)
        })
        .await
    }

    /// Removes the waiting records of `sessions`, so that none of them starts.
    /// True while a claimed record of them is still being handled.
    pub async fn withdraw_sessions_async(&self, sessions: BTreeSet<String>) -> QueueResult<bool> {
        self.blocking(move |queue| {
            let _guard = queue.lane.lock();
            storage::withdraw_sessions(&queue.root, &sessions)
        })
        .await
    }

    /// Routes of pending and processing records, and which candidates settled.
    /// The lane orders the live read; the settled scan runs outside it.
    pub async fn live_routes_async(
        &self,
        candidates: HashSet<String>,
    ) -> QueueResult<InboundRoutes> {
        self.blocking(move |queue| {
            let (turns, sessions) = {
                let _guard = queue.lane.lock();
                storage::live_routes(&queue.root)?
            };
            let settled_turns = storage::settled_turns(&queue.root, &candidates)?;
            Ok(InboundRoutes {
                turns,
                sessions,
                settled_turns,
            })
        })
        .await
    }

    pub async fn complete_async(
        &self,
        item: ClaimedInboundEvent,
        metadata: Value,
    ) -> QueueResult<bool> {
        #[cfg(feature = "e2e-fixtures")]
        fixture::before_settlement(&self.root).await?;
        self.blocking(move |queue| queue.complete(&item, metadata))
            .await
    }

    pub async fn fail_async(
        &self,
        item: ClaimedInboundEvent,
        error: String,
        metadata: Value,
    ) -> QueueResult<bool> {
        self.blocking(move |queue| queue.fail(&item, &error, metadata))
            .await
    }

    pub async fn defer_async(&self, item: ClaimedInboundEvent, error: String) -> QueueResult<bool> {
        self.blocking(move |queue| queue.defer(&item, &error)).await
    }

    pub async fn park_async(&self, item: ClaimedInboundEvent, error: String) -> QueueResult<bool> {
        self.blocking(move |queue| queue.park_for_process_replacement(&item, &error))
            .await
    }

    pub fn new(butler_data: &Path) -> Self {
        Self {
            root: butler_data.join(butler_platform::data_paths::INBOUND),
            owner_id: format!("{}:{}", std::process::id(), uuid::Uuid::new_v4()),
            lane: Arc::new(Mutex::new(())),
            enqueue_wake: Arc::new(Notify::new()),
            settlements: Arc::default(),
            stops: Arc::default(),
        }
    }

    /// Wait exactly for the next durable deferral deadline, if one exists.
    pub async fn cancel_pending_async(&self) -> QueueResult<()> {
        self.blocking(move |queue| {
            let _lane = queue.lane.lock();
            storage::cancel_pending(&queue.root)
        })
        .await
    }

    pub async fn next_deferred_delay(&self) -> QueueResult<Option<std::time::Duration>> {
        self.blocking(move |queue| storage::next_delay(&queue.root))
            .await
    }

    /// Observe external queue writes and service control files before recovery.
    pub async fn observe_changes(
        &self,
        signals: Vec<PathBuf>,
    ) -> QueueResult<super::FileChangeWatch> {
        super::FileChangeWatch::observe(self.root.clone(), signals)
            .await
            .map_err(|error| {
                InboundQueueError::new(InboundQueueCode::InboundQueueIoFailed, error.to_string())
            })
    }

    pub async fn wait_for_enqueue(&self) {
        self.enqueue_wake.notified().await;
    }

    pub fn observe_settlements(&self, listener: InboundSettlementListener) {
        self.settlements.add(listener);
    }

    /// Calls `listener` with the turn of every queued stop: those already
    /// waiting now, later ones when they are queued.
    pub async fn observe_stops(&self, listener: InboundStopListener) -> QueueResult<()> {
        self.blocking(move |queue| {
            let _guard = queue.lane.lock();
            for turn in storage::queued_stops(&queue.root)? {
                listener(&turn);
            }
            queue.stops.add(listener);
            Ok(())
        })
        .await
    }

    /// Whether a stop of this turn is still queued or being processed.
    pub async fn stop_queued(&self, turn: String) -> QueueResult<bool> {
        self.blocking(move |queue| {
            let _guard = queue.lane.lock();
            Ok(storage::queued_stops(&queue.root)?.contains(&turn))
        })
        .await
    }

    pub fn enqueue_idempotent(&self, envelope: JsonDocument) -> QueueResult<QueuedInboundEvent> {
        self.enqueue_idempotent_with_metadata(envelope, Map::new())
    }

    pub fn enqueue_idempotent_with_metadata(
        &self,
        envelope: JsonDocument,
        metadata: Map<String, Value>,
    ) -> QueueResult<QueuedInboundEvent> {
        self.publish(envelope, metadata, true)
    }

    fn publish(
        &self,
        envelope: JsonDocument,
        mut metadata: Map<String, Value>,
        durable: bool,
    ) -> QueueResult<QueuedInboundEvent> {
        capture_trace_context(&mut metadata)?;
        let timing = super::command_timing::CommandTiming::new("inbound_enqueue");
        let _guard = self.lane.lock();
        timing.mark("lock_acquired");
        let result = storage::enqueue_idempotent(&self.root, envelope, metadata, durable);
        timing.mark("record_published");
        if let Ok(record) = &result {
            // The record is visible before its enqueuer receives the receipt.
            butler_platform::secure_fs::abort_point("inbound_enqueue_renamed");
            // The lane is still held, so nothing claims the stop before its turn is cut.
            if let Some(turn) = storage::queued_stop(&self.root, record) {
                self.stops.queued(&turn);
            }
            // Either this write or its reconstructing owner is already durable.
            self.enqueue_wake.notify_one();
        }
        result
    }

    pub fn find_idempotent(
        &self,
        envelope: &JsonDocument,
    ) -> QueueResult<Option<QueuedInboundEvent>> {
        let _guard = self.lane.lock();
        storage::find_idempotent(&self.root, envelope)
    }

    pub fn claim_eligible(
        &self,
        limit: usize,
        eligible: impl FnMut(&QueuedInboundEvent) -> bool,
    ) -> QueueResult<Vec<ClaimedInboundEvent>> {
        let _guard = self.lane.lock();
        storage::claim(&self.root, &self.owner_id, limit, eligible)
    }

    pub fn complete(&self, item: &ClaimedInboundEvent, metadata: Value) -> QueueResult<bool> {
        let _guard = self.lane.lock();
        let accepted = storage::settle(&self.root, item, "processed", None, metadata)?;
        self.settlements.settled(accepted);
        Ok(accepted)
    }

    /// Settles a claimed record as failed with `error`; it is not retried.
    pub fn fail(
        &self,
        item: &ClaimedInboundEvent,
        error: &str,
        metadata: Value,
    ) -> QueueResult<bool> {
        let _guard = self.lane.lock();
        let accepted = storage::settle(&self.root, item, "failed", Some(error), metadata)?;
        self.settlements.settled(accepted);
        Ok(accepted)
    }

    /// Returns a claimed record to pending, metadata kept, for another attempt
    /// after a backoff (1 s, doubling per deferral, at most 60 s).
    pub fn defer(&self, item: &ClaimedInboundEvent, error: &str) -> QueueResult<bool> {
        let _guard = self.lane.lock();
        storage::defer(&self.root, item, error)
    }

    pub fn park_for_process_replacement(
        &self,
        item: &ClaimedInboundEvent,
        error: &str,
    ) -> QueueResult<bool> {
        let _guard = self.lane.lock();
        storage::park(&self.root, item, error)
    }

    pub fn recover_runtime_interruptions(&self) -> QueueResult<usize> {
        let _guard = self.lane.lock();
        storage::recover_runtime_interruptions(&self.root)
    }

    /// Removes settled records past their retention after startup recovery has
    /// looked up the records it still needs. Takes the lane for one file at a
    /// time so messages can proceed during cleanup.
    pub fn prune_terminal(&self, stop: &tokio_util::sync::CancellationToken) -> QueueResult<()> {
        for path in storage::terminal_files(&self.root)? {
            if stop.is_cancelled() {
                return Ok(());
            }
            let _guard = self.lane.lock();
            storage::remove_expired(&self.root, &path);
        }
        Ok(())
    }

    pub fn recover_stale_processing_except(&self, active: &HashSet<String>) -> QueueResult<usize> {
        let _guard = self.lane.lock();
        storage::recover_stale(&self.root, &self.owner_id, active)
    }
}

fn capture_trace_context(metadata: &mut Map<String, Value>) -> QueueResult<()> {
    if !metadata.contains_key("traceContext") {
        let context = butler_log::TraceContext::current();
        if context.trace_id.is_some() {
            let value = serde_json::to_value(context).map_err(|error| {
                InboundQueueError::new(InboundQueueCode::InboundQueueIoFailed, error.to_string())
            })?;
            metadata.insert("traceContext".into(), value);
        }
    }
    Ok(())
}
