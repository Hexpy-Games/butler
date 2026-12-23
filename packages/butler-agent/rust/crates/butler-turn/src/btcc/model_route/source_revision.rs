use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use crate::btcc::TurnRecord;

/// One Turn's activity and model-route projections share this sequence.
/// It retains no Turn, provider, store, or callback.
#[derive(Clone)]
pub struct GuidedSourceRevision(Arc<AtomicU64>);

impl GuidedSourceRevision {
    /// Starts from the revision a suspended turn's presentation reached.
    pub fn from_turn(turn: &TurnRecord) -> Self {
        let restored = turn
            .authority_continuation
            .as_ref()
            .and_then(|continuation| continuation.presentation.as_ref())
            .map_or(0, |presentation| presentation.source_revision);
        Self(Arc::new(AtomicU64::new(restored)))
    }

    /// Advances and returns the next revision.
    pub fn next(&self) -> u64 {
        self.0.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// The current revision.
    pub fn current(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}
