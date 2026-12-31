//! Read a child's inherited origin even when a later instruction started it.
use super::*;
use crate::btcc::ScheduleRunContext;

impl SubsessionService {
    /// Whether this child's work began with or opened content from outside Butler.
    pub async fn began_outside(&self, child_session: &str) -> Result<bool, BtccError> {
        Ok(self
            .next_run_context(child_session)
            .await?
            .is_some_and(|run| run.connector_event))
    }

    /// Whether outside text was opened in this session or a descendant.
    pub async fn opened_outside(&self, session: &str) -> Result<bool, BtccError> {
        Ok(self.repository.opened_outside(session.into()).await?)
    }

    /// Connector origin accumulates; attendance comes from the latest instruction,
    /// falling back to the immutable task packet until the first instruction.
    pub async fn instruction_run_context(
        &self,
        session: &str,
    ) -> Result<Option<ScheduleRunContext>, BtccError> {
        let stored = self
            .repository
            .instruction_run_context(session.into())
            .await
            .map_err(BtccError::from)?;
        let initial = self
            .repository
            .by_child(session.into())
            .await
            .map_err(BtccError::from)?
            .and_then(|r| r.packet.schedule_run);
        Ok(match (stored, initial) {
            (Some(mut run), Some(initial)) => {
                run.connector_event |= initial.connector_event;
                run.delivered |= initial.delivered;
                run.exact_addresses |= initial.exact_addresses;
                Some(run)
            }
            (run, initial) => run.or(initial),
        })
    }

    /// The run the next turn of a delegated session starts with.
    /// Outside text opened in the session or below it marks the run.
    /// A session nobody delegated has no such run.
    pub(super) async fn next_run_context(
        &self,
        session: &str,
    ) -> Result<Option<ScheduleRunContext>, BtccError> {
        let Some(relation) = self.repository.by_child(session.into()).await? else {
            return Ok(None);
        };
        self.repository
            .next_run_context(session.into(), relation.packet.schedule_run)
            .await
            .map_err(BtccError::from)
    }
}
