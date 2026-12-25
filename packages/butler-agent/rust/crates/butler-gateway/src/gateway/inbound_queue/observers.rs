//! Owned notifications of queue records: settled ones once durable, stops once queued.
use parking_lot::Mutex;
use std::sync::Arc;

pub type InboundSettlementListener = Arc<dyn Fn() + Send + Sync>;
pub type InboundStopListener = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Default)]
pub(super) struct Observers(Mutex<Vec<InboundSettlementListener>>);

impl std::fmt::Debug for Observers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettlementObservers")
            .finish_non_exhaustive()
    }
}

impl Observers {
    pub(super) fn add(&self, observer: InboundSettlementListener) {
        self.0.lock().push(observer);
    }

    pub(super) fn settled(&self, accepted: bool) {
        if accepted {
            for observer in self.0.lock().iter() {
                observer();
            }
        }
    }
}

#[derive(Default)]
pub(super) struct StopObservers(Mutex<Vec<InboundStopListener>>);

impl std::fmt::Debug for StopObservers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StopObservers").finish_non_exhaustive()
    }
}

impl StopObservers {
    pub(super) fn add(&self, observer: InboundStopListener) {
        self.0.lock().push(observer);
    }

    pub(super) fn queued(&self, turn_id: &str) {
        for observer in self.0.lock().iter() {
            observer(turn_id);
        }
    }
}
