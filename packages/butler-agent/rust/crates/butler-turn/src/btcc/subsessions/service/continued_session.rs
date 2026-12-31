use super::{SubsessionService, outside_reading::prior_relation_id};
use crate::btcc::{
    BtccError, ChildRole, StoredSubsessionDelegation, agent_loop::copied_session_ref,
};

impl SubsessionService {
    /// Copies only the named Steward's session in the same chat and workspace, excluding outside
    /// starts and withheld text, and requiring a copyable provider session from the latest turn.
    /// An open delegation can still run and read more before the copy is made.
    pub(super) async fn continued_session(
        &self,
        stored: &StoredSubsessionDelegation,
        workspace_path: &str,
    ) -> Result<Option<String>, BtccError> {
        if stored.packet.child_role != ChildRole::Steward {
            return Ok(None);
        }
        let Some(id) = prior_relation_id(stored.packet.prior_context.as_deref()) else {
            return Ok(None);
        };
        let Some(prior) = self.repository.relation_by_id(id).await? else {
            return Ok(None);
        };
        if prior.parent_session_id != stored.parent_session_id
            || prior.packet.child_role != ChildRole::Steward
            || self.relation_is_eligible(&prior).await?
            || self.began_outside(&prior.child_session_id).await?
            || self
                .child_text_withheld(&stored.parent_turn_id, &prior.child_session_id)
                .await?
        {
            return Ok(None);
        }
        let Some(binding) = self
            .bindings
            .get_by_session_id(&prior.child_session_id)
            .await?
        else {
            return Ok(None);
        };
        if binding.workspace_path != workspace_path {
            return Ok(None);
        }
        let Some(last_turn) = self
            .repository
            .latest_turn_id(prior.child_session_id.clone())
            .await
        else {
            return Ok(None);
        };
        let provider = stored.packet.model_ref.split('/').next().unwrap_or("");
        Ok(copied_session_ref(
            binding.provider_thread_ref.as_deref(),
            provider,
            &prior.child_session_id,
            &last_turn,
            &stored.child_turn_id,
        ))
    }
}
