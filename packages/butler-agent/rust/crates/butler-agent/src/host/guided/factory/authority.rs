use std::sync::Arc;

use super::GuidedTurnFactoryAdapter;
use crate::host::{GuidedActivity, TurnGuard};
use butler_turn::btcc::{
    AuthorityPort, BtccError, GuidedInvocation, GuidedPresentation, PolicyRole, PortFuture,
    SemanticTurn, TurnRecord,
};

impl GuidedTurnFactoryAdapter {
    pub(super) async fn guarded(
        &self,
        turn: &TurnRecord,
        semantic: &SemanticTurn,
        role: &PolicyRole,
    ) -> Result<(TurnGuard, String), BtccError> {
        let guard = self.guard(turn, semantic, role).await?;
        let words = self.ordering_words(&guard, turn, role).await?;
        Ok((guard, words))
    }

    /// What the turn starts with, including the schedule that owns it.
    pub(super) async fn guard(
        &self,
        turn: &TurnRecord,
        semantic: &SemanticTurn,
        role: &PolicyRole,
    ) -> Result<TurnGuard, BtccError> {
        let schedule = self.subsessions.owning_schedule(&turn.session_id).await?;
        let schedule_owned = schedule.is_some();
        let mut guard = TurnGuard::new(&turn.context, semantic.authority.as_ref(), schedule, role);
        if let Some(reading) = self
            .subsessions
            .inherited_reading(turn, role, schedule_owned)
            .await?
        {
            guard.inherit(reading);
        }
        Ok(guard)
    }

    pub(super) async fn ordering_words(
        &self,
        turn_guard: &TurnGuard,
        turn: &TurnRecord,
        role: &PolicyRole,
    ) -> Result<String, BtccError> {
        Ok(match turn_guard.ordered_by() {
            Some(words) => words.to_owned(),
            None => self.trusted_user_message(turn, role).await?,
        })
    }

    pub(super) async fn trusted_user_message(
        &self,
        turn: &butler_turn::btcc::TurnRecord,
        role: &butler_turn::btcc::PolicyRole,
    ) -> Result<String, BtccError> {
        // A Steward's or Worker's input is a packet with model-written briefs and upstream
        // summaries; only the user's own words in it lend site trust.
        if matches!(
            role,
            butler_turn::btcc::PolicyRole::Steward | butler_turn::btcc::PolicyRole::Worker
        ) {
            Ok(self
                .subsessions
                .user_request(&turn.session_id)
                .await?
                .unwrap_or_default())
        } else {
            Ok(turn.text_unless_outside())
        }
    }
}

pub(super) struct BoundAuthority {
    turn_id: String,
    activity: Arc<GuidedActivity>,
}

impl BoundAuthority {
    pub(super) fn new(turn_id: String, activity: Arc<GuidedActivity>) -> Self {
        Self { turn_id, activity }
    }
}

impl AuthorityPort for BoundAuthority {
    fn presentation<'a>(
        &'a self,
        invocation: GuidedInvocation<'a>,
    ) -> PortFuture<'a, Option<GuidedPresentation>> {
        Box::pin(async move {
            if invocation.turn.turn_id != self.turn_id {
                return Err(BtccError::relayed(
                    "guided_authority_turn_mismatch",
                    "Activity owner belongs to a different Turn",
                ));
            }
            Ok(Some(GuidedPresentation {
                source_revision: self.activity.source_revision(),
                activity: self.activity.snapshot(),
            }))
        })
    }
}
