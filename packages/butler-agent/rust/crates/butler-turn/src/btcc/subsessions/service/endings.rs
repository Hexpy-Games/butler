//! Finish canonical Work closeout before exposing a durable terminal card.
use super::*;

impl SubsessionService {
    pub(super) async fn commit_completion(
        &self,
        completion: crate::btcc::storage::ChildCompletion,
    ) -> Result<(), BtccError> {
        let staged = self
            .repository
            .prepare_ending(completion.clone(), (self.now)())
            .await
            .map_err(BtccError::from)?;
        let (session, turn) = (completion.session.clone(), completion.turn.clone());
        let record_only = completion.record_only;
        let completion = if let Some((mut staged, stopped)) = staged {
            // An older ending of this turn closes as this call asks: never delivered.
            staged.record_only |= record_only;
            for (session, turn) in stopped {
                self.stop_closed_turn(&session, &turn).await?;
            }
            self.close_canonical_work(&staged.session).await?;
            staged
        } else {
            completion
        };
        let stopped = self
            .repository
            .commit_result(completion, (self.now)())
            .await
            .map_err(BtccError::from)?;
        for (session, turn) in stopped {
            self.stop_closed_turn(&session, &turn).await?;
        }
        if record_only {
            self.settle_recorded_result(&session, &turn).await?;
        }
        Ok(())
    }

    async fn close_canonical_work(&self, session: &str) -> Result<(), BtccError> {
        #[cfg(feature = "e2e-fixtures")]
        super::handoff_hold::ending(b"fenced").await?;
        for turn in self
            .repository
            .ending_work_turns(session.into())
            .await
            .map_err(BtccError::from)?
        {
            self.work.abandon_bound_work_for_turn(turn).await?;
        }
        Ok(())
    }

    pub(super) async fn finish_pending_ending(&self, session: &str) -> Result<(), BtccError> {
        if let Some(completion) = self
            .repository
            .pending_ending(session.into())
            .await
            .map_err(BtccError::from)?
        {
            self.close_canonical_work(session).await?;
            let (turn, record_only) = (completion.turn.clone(), completion.record_only);
            let stopped = self
                .repository
                .commit_result(completion, (self.now)())
                .await
                .map_err(BtccError::from)?;
            for (session, turn) in stopped {
                self.stop_closed_turn(&session, &turn).await?;
            }
            if record_only {
                self.settle_recorded_result(session, &turn).await?;
            }
        }
        Ok(())
    }

    pub(super) async fn recover_endings(&self) -> Result<(), BtccError> {
        for completion in self
            .repository
            .pending_endings()
            .await
            .map_err(BtccError::from)?
        {
            self.close_canonical_work(&completion.session).await?;
            let session = completion.session.clone();
            let (turn, status) = (completion.turn.clone(), completion.status.clone());
            let record_only = completion.record_only;
            let stopped = self
                .repository
                .commit_result(completion, (self.now)())
                .await
                .map_err(BtccError::from)?;
            for (session, turn) in stopped {
                self.stop_closed_turn(&session, &turn).await?;
            }
            if record_only {
                self.settle_recorded_result(&session, &turn).await?;
            }
            self.deliver_child_result(&session, &status, record_only)
                .await?;
        }
        // Older builds saved some results without closing their cards.
        for (session, turn) in self
            .repository
            .close_saved_results((self.now)())
            .await
            .map_err(BtccError::from)?
        {
            self.stop_closed_turn(&session, &turn).await?;
        }
        Ok(())
    }
}
