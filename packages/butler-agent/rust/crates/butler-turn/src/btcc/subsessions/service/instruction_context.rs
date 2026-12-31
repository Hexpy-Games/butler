//! Read a child's inherited origin even when a later instruction started it.
use super::*;
use crate::btcc::ScheduleRunContext;

impl SubsessionService {
    /// Whether this child's work began with or opened content from outside Butler.
    pub(super) async fn began_outside(&self, child_session: &str) -> Result<bool, BtccError> {
        Ok(self
            .instruction_run_context(child_session)
            .await?
            .is_some_and(|run| run.connector_event))
    }

    /// Connector origin accumulates; attendance comes from the latest instruction,
    /// falling back to the immutable task packet until the first instruction.
    /// Outside text opened in this session or below it also marks the run.
    /// A session nobody delegated has no such run.
    pub async fn instruction_run_context(
        &self,
        session: &str,
    ) -> Result<Option<ScheduleRunContext>, BtccError> {
        let Some(relation) = self
            .repository
            .by_child(session.into())
            .await
            .map_err(BtccError::from)?
        else {
            return Ok(None);
        };
        let stored = self
            .repository
            .instruction_run_context(session.into())
            .await
            .map_err(BtccError::from)?;
        let initial = relation.packet.schedule_run;
        let mut run = match (stored, initial) {
            (Some(mut run), Some(initial)) => {
                run.connector_event |= initial.connector_event;
                run.delivered |= initial.delivered;
                Some(run)
            }
            (run, initial) => run.or(initial),
        };
        if self.repository.opened_below(session.into()).await? {
            run.get_or_insert_with(ScheduleRunContext::attended)
                .connector_event = true;
        }
        Ok(run)
    }
}
