//! Delegation starts at the parent's admitted effective tier, with prior ceilings retained.
use super::{StewardDelegationRequest, SubsessionService};
use crate::btcc::guided_turn::GuidedExecutionPolicy;
use crate::btcc::{AccessMode, AttachmentRef, BtccError, user_wrote};

impl SubsessionService {
    pub(super) async fn inherit_steward_access(
        &self,
        mut request: StewardDelegationRequest,
    ) -> Result<StewardDelegationRequest, BtccError> {
        request.access_mode = self
            .delegated_access(
                &request.parent_session_id,
                &request.parent_turn_id,
                request.access_mode.clone(),
                request.previous_relation_id.as_deref(),
            )
            .await?;
        // Only a turn the user wrote hands on "the user's own words".
        let by_user = self
            .repository
            .parent_turn(request.parent_turn_id.clone())
            .await?
            .is_some_and(|turn| user_wrote(&turn.context));
        request.user_request = if by_user && request.schedule_run.is_none() {
            self.repository
                .user_request(
                    request.parent_session_id.clone(),
                    request.parent_turn_id.clone(),
                    request.anchor_message_id.clone(),
                )
                .await
                .map_err(BtccError::from)?
        } else {
            None
        };
        request.attachments = self.parent_attachments(&request.parent_turn_id).await?;
        Ok(request)
    }

    async fn parent_attachments(&self, turn: &str) -> Result<Vec<AttachmentRef>, BtccError> {
        let parent = self.repository.parent_turn(turn.into()).await?;
        match parent
            .as_ref()
            .and_then(|turn| turn.context.get("attachments"))
            .filter(|value| !value.is_null())
        {
            Some(value) => serde_json::from_value(value.clone()).map_err(|error| {
                BtccError::relayed("delegation_attachments_invalid", error.to_string())
                    .with_source(error)
            }),
            None => Ok(Vec::new()),
        }
    }

    pub(super) async fn delegated_access(
        &self,
        session: &str,
        turn: &str,
        requested: AccessMode,
        previous: Option<&str>,
    ) -> Result<AccessMode, BtccError> {
        let admitted = self
            .repository
            .parent_turn(turn.into())
            .await?
            .filter(|t| t.session_id == session)
            .ok_or_else(|| {
                BtccError::relayed(
                    "delegation_parent_turn_missing",
                    "Delegating turn is missing.",
                )
            })?;
        let parent = GuidedExecutionPolicy::from_turn(&admitted, "").map_err(|_| {
            BtccError::relayed(
                "delegation_parent_policy_invalid",
                "Delegating turn policy is invalid.",
            )
        })?;
        let mut mode = requested.narrower(parent.access_mode);
        if let Some(previous) = previous {
            let prior = self
                .repository
                .relation_by_id(previous.into())
                .await
                .map_err(BtccError::from)?
                .filter(|r| r.parent_session_id == session)
                .ok_or_else(|| {
                    BtccError::relayed(
                        "delegation_previous_relation_missing",
                        "Previous work is missing.",
                    )
                })?;
            if let Some(limit) = self.repository.access_limit(prior).await? {
                mode = mode.narrower(limit);
            }
        }
        Ok(mode)
    }
}
