use super::super::{IngressDelivery, IngressError, IngressPoll, bind, shutdown};
use super::{DispatchDependencies, interrupted, needs_interruption_report, rejected};
use butler_gateway::gateway::{ClaimedInboundEvent, InboundQueue};
use butler_turn::btcc::{Btcc, BtccCode, BtccError, SubsessionService};
use butler_turn::workspace::SessionBindingStore;

async fn reply_committed(btcc: &Btcc, item: &ClaimedInboundEvent) -> Result<bool, BtccError> {
    let Ok(envelope) = bind::Envelope::from_record(&item.record) else {
        return Ok(false);
    };
    btcc.reply_committed(bind::routed_turn_id(&envelope)).await
}

pub(super) async fn interruption_report(
    item: &ClaimedInboundEvent,
    deps: &DispatchDependencies,
) -> Option<IngressPoll> {
    if !needs_interruption_report(&item.record) {
        return None;
    }
    match reply_committed(&deps.btcc, item).await {
        Ok(true) => None,
        Ok(false) => {
            interrupted::settle_returning_child(
                item,
                &deps.queue,
                &deps.bindings,
                deps.delivery.as_ref(),
                deps.subsessions.as_ref(),
                "crash-interrupted",
            )
            .await
        }
        Err(error) => {
            let _ = deps
                .queue
                .defer_async(item.clone(), error.code().into())
                .await;
            Some(IngressPoll::default())
        }
    }
}

pub(super) async fn defer_failure(
    item: &mut ClaimedInboundEvent,
    error: &IngressError,
    queue: &InboundQueue,
    btcc: &Btcc,
) -> bool {
    let committed = reply_committed(btcc, item).await;
    if matches!(committed, Ok(false)) {
        return false;
    }
    let cancelling = bind::Envelope::from_record(&item.record).is_ok_and(|envelope| {
        envelope
            .control
            .as_ref()
            .and_then(|control| control.get("kind"))
            .and_then(serde_json::Value::as_str)
            == Some("cancel_turn")
    });
    if cancelling {
        if rejected::safe_code(error).is_some() {
            return false;
        }
        let _ = queue.defer_async(item.clone(), error.code.into()).await;
    } else if error.message == shutdown::INTERRUPTED {
        let _ = queue.park_async(item.clone(), error.code.into()).await;
    } else if [
        BtccCode::SqliteContention.as_str(),
        BtccCode::TurnCancelled.as_str(),
        BtccCode::TurnFenced.as_str(),
    ]
    .contains(&error.message.as_str())
        || committed.is_err()
        || !needs_interruption_report(&item.record)
    {
        item.record
            .metadata
            .insert("recoveredFromRuntimeInterruption".into(), true.into());
        let _ = queue.defer_async(item.clone(), error.code.into()).await;
    } else {
        item.record
            .metadata
            .insert("replyCommitted".into(), true.into());
        return false;
    }
    true
}

/// Startup publishes only old interrupted outcomes; it never executes queued work.
pub(in crate::host::service::ingress) async fn recover_interrupted(
    item: ClaimedInboundEvent,
    queue: &InboundQueue,
    bindings: &SessionBindingStore,
    delivery: &dyn IngressDelivery,
    subsessions: &SubsessionService,
    btcc: &Btcc,
) -> Result<(), IngressError> {
    if !matches!(reply_committed(btcc, &item).await, Ok(false)) {
        queue
            .defer_async(item, "startup_reply_committed".into())
            .await?;
        return Ok(());
    }
    if interrupted::settle_returning_child(
        &item,
        queue,
        bindings,
        delivery,
        subsessions,
        "shutdown-interrupted",
    )
    .await
    .is_none()
    {
        queue
            .defer_async(item, "startup_turn_not_started".into())
            .await?;
    }
    Ok(())
}
