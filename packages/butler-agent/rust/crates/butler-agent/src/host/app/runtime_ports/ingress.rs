//! The App reservation admits through the existing durable native queue.

use std::sync::Arc;

use serde_json::{Value, json};

use butler_core::json::JsonDocument;
use butler_gateway::gateway::{
    AppCancellation, AppNativeIngress, AppTurn, ApplicationFuture, EnqueueReceipt,
    GatewayApplicationError, InboundQueue,
};
use butler_turn::btcc::PrincipalAuthority;

pub(crate) struct AppIngress {
    queue: Arc<InboundQueue>,
    authority: Arc<PrincipalAuthority>,
    reset: Arc<crate::host::service::data_reset::Control>,
}

impl AppIngress {
    pub(crate) fn new(
        queue: Arc<InboundQueue>,
        authority: Arc<PrincipalAuthority>,
        reset: Arc<crate::host::service::data_reset::Control>,
    ) -> Self {
        Self {
            queue,
            authority,
            reset,
        }
    }
}

impl AppNativeIngress for AppIngress {
    fn enqueue(&self, turn: AppTurn) -> ApplicationFuture<EnqueueReceipt> {
        let queue = self.queue.clone();
        let reset = self.reset.clone();
        Box::pin(async move {
            if reset.resetting() {
                return Err(GatewayApplicationError::Public {
                    status: 503,
                    code: "service_resetting".into(),
                    message: "Service is resetting.".into(),
                    source: None,
                });
            }
            let document = envelope(turn)?;
            let record = queue
                .enqueue_async(document)
                .await
                .map_err(GatewayApplicationError::internal_from)?;
            Ok(EnqueueReceipt {
                queue_id: record.queue_id,
            })
        })
    }

    fn find(&self, turn: AppTurn) -> ApplicationFuture<Option<EnqueueReceipt>> {
        let queue = self.queue.clone();
        let reset = self.reset.clone();
        Box::pin(async move {
            if reset.resetting() {
                return Err(GatewayApplicationError::Public {
                    status: 503,
                    code: "service_resetting".into(),
                    message: "Service is resetting.".into(),
                    source: None,
                });
            }
            let document = envelope(turn)?;
            queue
                .find_async(document)
                .await
                .map(|record| {
                    record.map(|item| EnqueueReceipt {
                        queue_id: item.queue_id,
                    })
                })
                .map_err(GatewayApplicationError::internal_from)
        })
    }

    fn delivering_claim(
        &self,
        message_id: String,
        turn_attempt: u64,
        claim: Option<String>,
    ) -> ApplicationFuture<Option<String>> {
        let queue = self.queue.clone();
        Box::pin(async move {
            queue
                .delivering_claim_async(event_id(&message_id, turn_attempt), claim)
                .await
                .map_err(GatewayApplicationError::internal_from)
        })
    }

    fn withdraw_failed(&self, queue_id: String) -> ApplicationFuture<bool> {
        let queue = self.queue.clone();
        Box::pin(async move {
            queue
                .withdraw_failed_async(queue_id)
                .await
                .map_err(GatewayApplicationError::internal_from)
        })
    }

    fn enqueue_cancel(&self, cancel: AppCancellation) -> ApplicationFuture<EnqueueReceipt> {
        let queue = self.queue.clone();
        Box::pin(async move {
            let mut value = json!({
                "eventId":format!("app-cancel:{}",cancel.request_id),
                "transport":"app","accountId":"local",
                "peer":{"kind":"dm","id":cancel.chat_id},
                "sender":{"id":"app-user","displayName":"User"},
                "message":{"id":format!("app-cancel-message:{}",cancel.request_id),"text":"","timestamp":cancel.requested_at},
                "routingHints":{"sessionId":cancel.session_id,"turnId":cancel.turn_id},
                "control":{"kind":"cancel_turn","requestId":cancel.request_id,"turnId":cancel.turn_id,"requestedAt":cancel.requested_at}
            });
            if let Some(claim) = cancel.app_queue_claim_id {
                value["routingHints"]["appQueueClaimId"] = claim.into();
            }
            let document =
                JsonDocument::from_value(&value).map_err(GatewayApplicationError::internal_from)?;
            let record = queue
                .enqueue_async(document)
                .await
                .map_err(GatewayApplicationError::internal_from)?;
            Ok(EnqueueReceipt {
                queue_id: record.queue_id,
            })
        })
    }

    fn stop_confirmed(&self, turn_id: String) -> ApplicationFuture<bool> {
        let authority = self.authority.clone();
        Box::pin(async move {
            authority
                .stop_confirmed(turn_id)
                .await
                .map_err(GatewayApplicationError::internal_from)
        })
    }
}

/// The native event identity of one App message attempt.
fn event_id(message_id: &str, turn_attempt: u64) -> String {
    if turn_attempt > 1 {
        format!("app-retry:{}:{message_id}:{turn_attempt}", message_id.len())
    } else {
        format!("app:{message_id}")
    }
}

fn envelope(turn: AppTurn) -> Result<JsonDocument, GatewayApplicationError> {
    let canonical_event_id = format!("app:{}", turn.message_id);
    let event_id = event_id(&turn.message_id, turn.turn_attempt);
    let mut value = json!({
        "eventId":event_id,
        "transport":"app",
        "accountId":turn.account_id,
        "peer":{"kind":turn.peer_kind,"id":turn.chat_id},
        "sender":{"id":turn.sender_id,"displayName":turn.sender_display_name},
        "message":{
            "id":turn.message_id,
            "text":turn.text,
            "attachments":turn.attachments,
            "timestamp":turn.timestamp,
        },
        "routingHints":{
            "sessionId":turn.session_id,
            "turnId":turn.turn_id,
        },
        "executionControls":turn.execution_controls,
        "appTurnContext":turn.app_turn_context,
        "raw":{"source":turn.raw_source},
    });
    if turn.turn_attempt != 0 {
        value["routingHints"]["turnAttempt"] = Value::from(turn.turn_attempt);
    }
    if turn.turn_attempt > 1 {
        value["routingHints"]["canonicalEventId"] = canonical_event_id.into();
    }
    if let Some(project) = turn.project_id {
        value["routingHints"]["projectId"] = project.into();
    }
    if let Some(claim) = turn.app_queue_claim_id {
        value["routingHints"]["appQueueClaimId"] = claim.into();
    }
    if let Some(image) = turn.image_admission {
        value["message"]["imageAdmission"] = image;
    }
    JsonDocument::from_value(&value).map_err(GatewayApplicationError::internal_from)
}
