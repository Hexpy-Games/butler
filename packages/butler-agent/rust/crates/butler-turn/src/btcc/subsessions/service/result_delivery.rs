//! Durable Worker result delivery to the owning Steward queue.

use super::*;
use crate::btcc::storage::PendingParentInput;
use crate::btcc::{BtccCode, BtccError};

impl SubsessionService {
    /// Publish the execution change only after the durable outbox update.
    pub async fn mark_result_delivered(&self, result: String) -> Result<(), BtccError> {
        if let Some(link) = self
            .repository
            .mark_delivered(result, (self.now)())
            .await
            .map_err(BtccError::from)?
        {
            let _ = self.changes.send(link);
        }
        Ok(())
    }

    pub(crate) async fn deliver_worker_results(&self) -> Result<(), BtccError> {
        let mut failure = None;
        for pending in self
            .repository
            .pending_parent_inputs()
            .await
            .map_err(BtccError::from)?
        {
            if pending.route != ParentResultRoute::StewardQueue {
                continue;
            }
            if let Err(error) = self.deliver_worker_result(pending).await {
                butler_core::diagnostic!(
                    "[native-btcc] Worker result delivery failed code={}",
                    error.code()
                );
                failure.get_or_insert(error);
            }
        }
        failure.map_or(Ok(()), Err)
    }

    async fn deliver_worker_result(&self, pending: PendingParentInput) -> Result<(), BtccError> {
        let parent = self
            .bindings
            .get_by_session_id(&pending.parent_session_id)
            .await
            .map_err(BtccError::from)?
            .ok_or_else(|| error(BtccCode::ParentStewardSessionRequired))?;
        if parent.role != SessionRole::Steward {
            return Err(error(BtccCode::ParentStewardSessionRequired));
        }
        let delegation = self
            .repository
            .by_child(pending.parent_session_id.clone())
            .await
            .map_err(BtccError::from)?
            .ok_or_else(|| error(BtccCode::SubsessionRelationMissing))?;
        if self.steward_closed(&delegation).await? {
            return self.mark_result_delivered(pending.result_id).await;
        }
        let crate::btcc::ParentResultInput::StewardQueue(input) = &pending.input else {
            return Err(error(BtccCode::SubsessionOutboxInvalid));
        };
        let timestamp = &input.timestamp;
        let mut text = input.text.clone();
        let worker = self
            .repository
            .relation_for_result(pending.result_id.clone())
            .await?;
        if let Some(worker) = &worker
            && let Some(new) = &worker.packet.superseded_by
        {
            let action = worker
                .packet
                .plan_action
                .as_ref()
                .map(|a| a.action_key.as_str())
                .unwrap_or("");
            text = format!(
                "Superseded Worker result: {} was replaced by {new} for action {action}; it is not this action's result.\n{text}",
                worker.relation_id
            );
        }
        let reasoning_effort = parent
            .metadata
            .as_ref()
            .and_then(|value| value.get("reasoning_effort"))
            .and_then(Value::as_str)
            .ok_or_else(|| error(BtccCode::ParentStewardContextRequired))?;
        let turn_id = crate::btcc::storage::worker_result_turn_id(&pending.result_id);
        let mut envelope = json!({"eventId":format!("worker-result:{}",pending.result_id),"transport":"app","accountId":"local","peer":{"kind":"dm","id":pending.parent_session_id},"sender":{"id":"butler-worker-result","displayName":"Worker"},"message":{"id":crate::btcc::storage::worker_result_message_id(&pending.result_id),"text":text,"timestamp":timestamp},"routingHints":{"sessionId":pending.parent_session_id,"turnId":turn_id},"nativeStewardContext":{"version":1,"role":"steward","projectName":parent.project_id.unwrap_or_default(),"workspacePath":parent.workspace_path,"modelRef":parent.model_ref,"reasoningEffort":reasoning_effort},"raw":{"source":"btcc-worker-result","resultId":pending.result_id,"parentRelationId":delegation.relation_id}});
        // The steward of an unattended schedule run stays unattended (D8).
        let mut run = self
            .instruction_run_context(&pending.parent_session_id)
            .await?;
        // A report holding outside text marks the turn it starts.
        if let Some(worker) = worker
            && self
                .repository
                .opened_below(worker.child_session_id.clone())
                .await?
        {
            run.get_or_insert_with(crate::btcc::ScheduleRunContext::attended)
                .connector_event = true;
        }
        if let (Some(run), Some(context)) = (
            run,
            envelope
                .get_mut("nativeStewardContext")
                .and_then(Value::as_object_mut),
        ) {
            context.insert("scheduleRun".into(), json!(run));
        }
        self.enqueue_child(SubsessionEnqueue {
            envelope,
            metadata: serde_json::Map::new(),
        })
        .await?;
        self.mark_result_delivered(pending.result_id).await
    }
}
