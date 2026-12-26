//! Publish crash/deadline outcomes before the App can replace their durable claims.

use super::{IngressDispatcher, IngressError, dispatch, recover_stale};
use std::{collections::HashSet, sync::Arc};
use tokio_util::sync::CancellationToken;

impl IngressDispatcher {
    pub(crate) async fn recover_interrupted(
        &self,
        stop: &CancellationToken,
    ) -> Result<(), IngressError> {
        recover_stale(self.queue.clone(), HashSet::new()).await?;
        // A queued stop cuts its turn at once and its record then ends it. A stop
        // queued before a restart cuts its turn again here; that matters for one
        // whose write is deferred.
        let btcc = self.btcc.clone();
        self.queue
            .observe_stops(Arc::new(move |turn: &str| btcc.interrupt_turn(turn)))
            .await?;
        // Stops go first: a stopped task closes before its interrupted work wakes it.
        while !stop.is_cancelled() {
            let queue = self.queue.clone();
            let items = tokio::task::spawn_blocking(move || {
                let stops = queue.claim_eligible(5, dispatch::is_stop)?;
                if stops.is_empty() {
                    queue.claim_eligible(5, dispatch::needs_interruption_report)
                } else {
                    Ok(stops)
                }
            })
            .await
            .map_err(|e| IngressError::new("inbound_queue_worker_failed", e.to_string()))??;
            if items.is_empty() {
                break;
            }
            for item in items {
                if dispatch::is_stop(&item.record) {
                    Box::pin(dispatch::one(item, self.dispatch_dependencies())).await;
                } else {
                    Box::pin(dispatch::recover_interrupted(
                        item,
                        &self.queue,
                        &self.bindings,
                        self.delivery.as_ref(),
                        self.subsessions.as_ref(),
                        &self.btcc,
                    ))
                    .await?;
                }
            }
        }
        Ok(())
    }
}
