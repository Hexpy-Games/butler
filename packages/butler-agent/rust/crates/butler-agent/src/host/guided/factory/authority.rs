use std::sync::Arc;

use super::GuidedTurnFactoryAdapter;
use crate::host::{GuidedActivity, TurnGuard};
use butler_turn::btcc::{
    AuthorityPort, BtccError, GuidedInvocation, GuidedPresentation, PolicyRole, PortFuture,
    SemanticTurn, TurnRecord,
};

impl GuidedTurnFactoryAdapter {
    /// What the turn starts with, including the schedule that owns it.
    pub(super) async fn guard(
        &self,
        turn: &TurnRecord,
        semantic: &SemanticTurn,
        role: &PolicyRole,
    ) -> Result<TurnGuard, BtccError> {
        let schedule = self.subsessions.owning_schedule(&turn.session_id).await?;
        Ok(TurnGuard::new(
            &turn.context,
            semantic.authority.as_ref(),
            schedule,
            role,
        ))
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
