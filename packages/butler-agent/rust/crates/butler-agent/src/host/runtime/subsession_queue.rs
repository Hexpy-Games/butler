//! Shared native queue adapter for BTCC child dispatch and recovery facts.

use std::sync::Arc;

use serde_json::{Value, json};

use butler_core::json::JsonDocument;
use butler_gateway::gateway::InboundQueue;
use butler_turn::btcc::{
    BtccError, InterruptedSubsessionEvent, SubsessionChildQueue, SubsessionEnqueue,
};

pub(crate) struct SubsessionQueue(pub(crate) Arc<InboundQueue>);

impl SubsessionChildQueue for SubsessionQueue {
    fn enqueue(&self, input: SubsessionEnqueue) -> Result<(), BtccError> {
        let document = JsonDocument::from_value(&input.envelope)
            .map_err(|source| invalid().with_source(source))?;
        self.0
            .enqueue_idempotent_with_metadata(document, input.metadata)
            .map(|_| ())
            .map_err(queue_error)
    }

    fn interrupted_event(
        &self,
        event_id: &str,
        session_id: &str,
        turn_id: &str,
    ) -> Result<Option<InterruptedSubsessionEvent>, BtccError> {
        let lookup = JsonDocument::from_value(&json!({"eventId":event_id}))
            .map_err(|source| invalid().with_source(source))?;
        let Some(record) = self.0.find_idempotent(&lookup).map_err(queue_error)? else {
            return Ok(None);
        };
        let parked = record
            .metadata
            .get("recoveredFromRuntimeInterruption")
            .and_then(Value::as_bool)
            == Some(true)
            && record
                .metadata
                .get("sameLogicalTurnContinuation")
                .and_then(Value::as_bool)
                == Some(true);
        let stale = record
            .metadata
            .get("recoveredFromProcessing")
            .and_then(Value::as_bool)
            == Some(true)
            && matches!(
                record
                    .metadata
                    .get("recoveryReason")
                    .and_then(Value::as_str),
                Some("processing_owner_dead" | "processing_lease_expired")
            );
        if !parked && !stale {
            return Ok(None);
        }
        let recovery_id = record
            .metadata
            .get("interruptedClaimId")
            .and_then(Value::as_str)
            .or_else(|| {
                record
                    .metadata
                    .get("previousProcessing")
                    .and_then(|value| value.get("claimId"))
                    .and_then(Value::as_str)
            })
            .filter(|value| !value.is_empty());
        let envelope: Value = record
            .envelope
            .read()
            .map_err(|source| invalid().with_source(source))?;
        let matches = envelope
            .pointer("/routingHints/sessionId")
            .and_then(Value::as_str)
            == Some(session_id)
            && envelope
                .pointer("/routingHints/turnId")
                .and_then(Value::as_str)
                == Some(turn_id)
            && envelope.get("eventId").and_then(Value::as_str) == Some(event_id);
        if !matches {
            return Ok(None);
        }
        let Some((message_id, message, recovery_id)) = envelope
            .pointer("/message/id")
            .and_then(Value::as_str)
            .zip(envelope.pointer("/message/text").and_then(Value::as_str))
            .zip(recovery_id)
            .map(|((id, message), recovery)| (id, message, recovery))
        else {
            return Ok(None);
        };
        Ok(Some(InterruptedSubsessionEvent {
            event_id: event_id.into(),
            message_id: message_id.into(),
            message: message.into(),
            recovery_id: recovery_id.into(),
        }))
    }
}

fn invalid() -> BtccError {
    BtccError::relayed(
        "subsession_dispatch_intent_invalid",
        "Subsession dispatch intent is invalid",
    )
}

fn queue_error(error: butler_gateway::gateway::InboundQueueError) -> BtccError {
    BtccError::relay(error.code(), error.message(), error)
}
