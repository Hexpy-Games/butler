use crate::btcc::continuation_budget::TurnContinuationBudgetLimits;
use crate::btcc::turn::{
    CanonicalMessageStore, ContinuationBudgetTransition, HostDependencies,
    ModelRoundAcceptanceWrite, ModelRoundKey, ModelRouteEventWrite, PortFuture, PreparedTurn,
    ProgressEventRepository, ProgressWrite, SettledTurn, StateExecutionClaim,
    StopPersistenceOutcome, StorageReadiness, TransitionCommitError, TurnRecord, TurnSemanticState,
    TurnStore, TurnTransition,
};
use crate::btcc::{BtccError, ProgressDestination, TurnCommand};
use butler_canon::store::{outside_text_sql, outside_text_test_sql};
use rusqlite::{OptionalExtension, params};
use tokio_util::sync::CancellationToken;

use super::operation_input::{CanonicalDelivery, TurnVersion};
use super::{
    BtccStorage, StorageError, admission, budget, canonical, claims, hydration, model, progress,
    readiness, stop, transitions,
};
use crate::btcc::StorageCode;

/// The turn store and the repositories that share its storage.
#[derive(Clone)]
pub struct BtccRepositories {
    pub(super) storage: BtccStorage,
    /// Ephemeral draft delivery shared by repository clones.
    pub thinking: crate::btcc::AnswerDraftPublisher,
    pub answer_drafts: crate::btcc::AnswerDraftPublisher,
    pub(super) continuation_limits: Option<TurnContinuationBudgetLimits>,
}

impl TurnStore for BtccRepositories {
    fn load_or_admit(&self, prepared: &PreparedTurn) -> PortFuture<'_, (TurnRecord, bool)> {
        let command = prepared.command.clone();
        let recovery_attempt = match &command {
            TurnCommand::Run(command) => command.recovery_attempt,
            TurnCommand::Wake(command) => command.recovery_attempt,
            TurnCommand::Resume(command) => command.recovery_attempt,
        };
        let admission_input_hash = prepared.admission_input_hash.clone();
        let storage = self.storage.clone();
        let limits = self.continuation_limits.clone();
        Box::pin(async move {
            let (mut turn, fresh) =
                admission::load_or_admit(&storage, command, admission_input_hash, limits).await?;
            // Only the user starts another attempt, so approvals can wait for them.
            if recovery_attempt.is_some_and(|attempt| attempt > 1)
                && turn.semantic_state == TurnSemanticState::Admitted
                && let Some(unattended) = turn.context.pointer_mut("/scheduleRun/unattended")
                && unattended.as_bool() == Some(true)
            {
                let turn_id = turn.turn_id.clone();
                storage
                    .execute(move |db| {
                        db.execute(
                            "UPDATE btcc_turns SET context_json=json_set(context_json,'$.scheduleRun.unattended',json('false')) \
                             WHERE turn_id=?1 AND semantic_state='admitted' AND json_extract(context_json,'$.scheduleRun.unattended')=1",
                            [turn_id],
                        )
                        .map_err(StorageError::sqlite)?;
                        Ok(())
                    })
                    .await?;
                *unattended = serde_json::Value::Bool(false);
            }
            Ok((turn, fresh))
        })
    }
    fn find_turn(&self, turn_id: &str) -> PortFuture<'_, Option<TurnRecord>> {
        let storage = self.storage.clone();
        let id = turn_id.to_owned();
        Box::pin(async move {
            storage
                .execute(move |db| hydration::find_turn(db, &id))
                .await
                .map_err(BtccError::from)
        })
    }
    fn close_undeliverable(&self, turn_id: &str) -> PortFuture<'_, bool> {
        let storage = self.storage.clone();
        let id = turn_id.to_owned();
        Box::pin(async move {
            storage
                .execute(move |db| stop::close_undeliverable(db, &id))
                .await
                .map_err(BtccError::from)
        })
    }
    fn resume_authority(&self, turn_id: &str) -> PortFuture<'_, Option<TurnRecord>> {
        let storage = self.storage.clone();
        let id = turn_id.to_owned();
        Box::pin(async move {
            storage
                .execute(move |db| {
                    let timing = crate::btcc::agent_loop::command_timing::CommandTiming::new(
                        "authority_storage",
                    );
                    transitions::resume_authority(db, &id)?;
                    timing.mark("transition_done");
                    let turn = hydration::find_turn(db, &id);
                    timing.mark("hydrated");
                    turn
                })
                .await
                .map_err(BtccError::from)
        })
    }
    fn acquire_state_claim(&self, turn: &TurnRecord) -> PortFuture<'_, StateExecutionClaim> {
        let storage = self.storage.clone();
        let turn = TurnVersion::from(turn);
        Box::pin(async move {
            storage
                .execute_with_owner(move |db, owner| claims::acquire(db, owner, &turn))
                .await
                .map_err(BtccError::from)
        })
    }
    fn commit_transition(
        &self,
        turn: &TurnRecord,
        claim: &StateExecutionClaim,
        transition: &TurnTransition,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<(), TransitionCommitError>> + Send + '_>,
    > {
        let storage = self.storage.clone();
        let turn = TurnVersion::from(turn);
        let claim = claim.clone();
        let transition = transition.clone();
        Box::pin(async move {
            storage
                .execute(move |db| transitions::commit(db, &turn, &claim, &transition))
                .await
                .map_err(|error| {
                    if error.code() == "transition_contention" {
                        TransitionCommitError::Contention
                    } else {
                        TransitionCommitError::Failure(BtccError::from(error))
                    }
                })
        })
    }
    fn activate_successor(&self, turn_id: &str) -> PortFuture<'_, TurnRecord> {
        let storage = self.storage.clone();
        let id = turn_id.to_owned();
        Box::pin(async move {
            storage
                .execute(move |db| {
                    hydration::find_turn(db, &id)?.ok_or_else(|| {
                        super::common::error(StorageCode::TurnMissing, "BTCC Turn is missing")
                    })
                })
                .await
                .map_err(BtccError::from)
        })
    }
    fn stop(&self, turn_id: &str) -> PortFuture<'_, StopPersistenceOutcome> {
        let storage = self.storage.clone();
        let id = turn_id.to_owned();
        Box::pin(async move {
            storage
                .execute(move |db| stop::stop(db, &id))
                .await
                .map_err(BtccError::from)
        })
    }
    fn settled_turns(&self, session_id: &str) -> PortFuture<'_, Vec<SettledTurn>> {
        let storage = self.storage.clone();
        let id = session_id.to_owned();
        Box::pin(async move {
            storage
                .execute(move |db| transitions::answered::settled_turns(db, &id))
                .await
                .map_err(BtccError::from)
        })
    }
    fn close_settled(&self, settled: Vec<SettledTurn>) -> PortFuture<'_, ()> {
        let storage = self.storage.clone();
        Box::pin(async move {
            storage
                .execute(move |db| transitions::answered::close_settled(db, &settled))
                .await
                .map_err(BtccError::from)
        })
    }
    fn waiting_sessions(&self) -> PortFuture<'_, Vec<String>> {
        let storage = self.storage.clone();
        Box::pin(async move {
            storage
                .execute(transitions::answered::waiting_sessions)
                .await
                .map_err(BtccError::from)
        })
    }
    fn record_model_route_event(
        &self,
        write: ModelRouteEventWrite,
    ) -> PortFuture<'_, crate::btcc::RouteEventStatus> {
        let storage = self.storage.clone();
        Box::pin(async move {
            storage
                .execute(move |db| model::record_event(db, &write))
                .await
                .map_err(BtccError::from)
        })
    }
    fn load_model_route_attempt_history(
        &self,
        key: ModelRoundKey,
    ) -> PortFuture<'_, crate::btcc::AttemptHistory> {
        let storage = self.storage.clone();
        Box::pin(async move {
            storage
                .execute(move |db| model::load_history(db, &key))
                .await
                .map_err(BtccError::from)
        })
    }
    fn load_model_round_acceptance(
        &self,
        key: ModelRoundKey,
    ) -> PortFuture<'_, Option<crate::btcc::ModelRoundResult>> {
        let storage = self.storage.clone();
        let memo = storage.payload_memo();
        Box::pin(async move {
            storage
                .execute(move |db| {
                    model::load_acceptance(db, &key, &mut *super::payload::lock(&memo)?)
                })
                .await
                .map_err(BtccError::from)
        })
    }
    fn record_model_round_acceptance(
        &self,
        write: ModelRoundAcceptanceWrite,
    ) -> PortFuture<'_, ()> {
        let storage = self.storage.clone();
        let memo = storage.payload_memo();
        Box::pin(async move {
            storage
                .execute(move |db| {
                    model::record_acceptance(db, &write, &mut *super::payload::lock(&memo)?)
                })
                .await
                .map_err(BtccError::from)
        })
    }
    fn transition_continuation_budget(
        &self,
        write: ContinuationBudgetTransition,
    ) -> PortFuture<'_, crate::btcc::TurnContinuationBudgetState> {
        let storage = self.storage.clone();
        Box::pin(async move {
            let result = storage
                .execute(move |db| budget::transition(db, &write))
                .await
                .map_err(BtccError::from)?;
            if let Some(error) = result.terminal {
                return Err(error.into_btcc_error());
            }
            Ok(result.state)
        })
    }
}

impl CanonicalMessageStore for BtccRepositories {
    fn insert(&self, turn: &TurnRecord) -> PortFuture<'_, String> {
        let storage = self.storage.clone();
        let turn = CanonicalDelivery::from(turn);
        Box::pin(async move {
            storage
                .execute(move |db| canonical::insert(db, &turn))
                .await
                .map_err(BtccError::from)
        })
    }
}
impl ProgressEventRepository for BtccRepositories {
    fn model_thinking(&self, payload: serde_json::Value) {
        self.thinking.publish(payload);
    }
    fn answer_blocks_draft(&self, payload: serde_json::Value) {
        self.answer_drafts.publish(payload);
    }
    fn append(&self, write: ProgressWrite) -> PortFuture<'_, ()> {
        let storage = self.storage.clone();
        Box::pin(async move {
            storage
                .execute(move |db| progress::append(db, write))
                .await
                .map_err(BtccError::from)
        })
    }
    fn first_destination(&self, turn_id: &str) -> PortFuture<'_, Option<ProgressDestination>> {
        let storage = self.storage.clone();
        let id = turn_id.to_owned();
        Box::pin(async move {
            storage
                .execute(move |db| progress::first_destination(db, &id))
                .await
                .map_err(BtccError::from)
        })
    }
}
impl StorageReadiness for BtccRepositories {
    fn wait(&self, cancellation: CancellationToken) -> PortFuture<'_, ()> {
        let storage = self.storage.clone();
        Box::pin(async move { readiness::wait(&storage, cancellation).await })
    }
}
impl HostDependencies for BtccRepositories {
    fn close(&self) -> PortFuture<'_, ()> {
        Box::pin(async move { BtccRepositories::close(self).await.map_err(BtccError::from) })
    }
}

impl BtccRepositories {
    /// Repositories over the store with the configured continuation limits.
    pub fn new(
        storage: BtccStorage,
        continuation_limits: Option<TurnContinuationBudgetLimits>,
    ) -> Self {
        Self {
            storage,
            continuation_limits,
            thinking: Default::default(),
            answer_drafts: Default::default(),
        }
    }

    /// The immediately preceding turn in the same session if its text is visible to this turn.
    pub async fn visible_previous_turn_id(
        &self,
        session_id: &str,
        turn_id: &str,
    ) -> Result<Option<String>, BtccError> {
        let session_id = session_id.to_owned();
        let turn_id = turn_id.to_owned();
        self.storage
            .execute(move |db| {
                let withheld = outside_text_test_sql(&outside_text_sql("previous"), "current");
                db.query_row(
                    &format!(
                        "SELECT previous.turn_id FROM btcc_turns current
                         JOIN btcc_turns previous ON previous.rowid = (
                             SELECT rowid FROM btcc_turns WHERE session_id=?1 AND rowid < current.rowid
                             ORDER BY rowid DESC LIMIT 1
                         )
                         WHERE current.turn_id=?2 AND NOT {withheld}"
                    ),
                    params![session_id, turn_id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StorageError::sqlite)
            })
            .await
            .map_err(BtccError::from)
    }

    /// The repository that removes permanently deleted sessions.
    pub fn turn_purge(&self) -> super::SqlitePurgeRepository {
        super::SqlitePurgeRepository::new(self.storage.clone())
    }

    /// The context compaction repository.
    pub fn context_compactions(&self) -> super::ContextCompactionRepository {
        super::ContextCompactionRepository::new(self.storage.clone())
    }

    /// Closes the shared store.
    pub async fn close(&self) -> Result<(), StorageError> {
        self.storage.close().await
    }
}
