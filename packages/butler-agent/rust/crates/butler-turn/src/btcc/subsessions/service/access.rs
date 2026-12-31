//! Delegation starts at the parent's admitted effective tier, with prior ceilings retained.
use super::{StewardDelegationRequest, SubsessionService};
use crate::btcc::guided_turn::GuidedExecutionPolicy;
use crate::btcc::{AccessMode, AttachmentRef, BtccError, ScheduleRunContext, TurnRecord};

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
        let (outside, followup_text) = {
            let parent = self
                .repository
                .parent_turn(request.parent_turn_id.clone())
                .await?;
            // Text from outside is not handed on as "the user's own words".
            let outside = parent.as_ref().is_some_and(TurnRecord::text_from_outside);
            // A later answer hands on only what the user typed or the card showed.
            let followup_text = parent
                .as_ref()
                .filter(|turn| {
                    turn.context
                        .get("messageOrigin")
                        .and_then(serde_json::Value::as_str)
                        == Some("question_followup")
                })
                .map(|turn| {
                    // The parent opened outside text after it started, so omit the card text.
                    if request
                        .schedule_run
                        .as_ref()
                        .is_some_and(|run| run.connector_event)
                    {
                        turn.question_followup_typed_text()
                    } else {
                        turn.text_unless_outside()
                    }
                });
            (outside, followup_text)
        };
        request.user_request = if let Some(text) = followup_text {
            (!text.trim().is_empty()).then_some(text)
        } else if request.schedule_run.is_none() && !outside {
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
        if self.follows_outside(&request).await? {
            request
                .schedule_run
                .get_or_insert_with(ScheduleRunContext::attended)
                .connector_event = true;
        }
        request.attachments = self.parent_attachments(&request.parent_turn_id).await?;
        Ok(request)
    }

    async fn follows_outside(&self, request: &StewardDelegationRequest) -> Result<bool, BtccError> {
        let Some(relation_id) = &request.previous_relation_id else {
            return Ok(false);
        };
        let Some(relation) = self.repository.relation_by_id(relation_id.clone()).await? else {
            return Ok(false);
        };
        self.began_outside(&relation.child_session_id).await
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
