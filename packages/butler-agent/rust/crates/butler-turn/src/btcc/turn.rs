mod command;
mod contracts;
mod conversation;
mod failure;
pub use failure::runtime_failure_message;
mod host;
mod outside;
pub(in crate::btcc) use outside::user_requested;
pub use outside::{opened_outside, outside_run, read_outside_answer, user_schedule, user_typed};
mod ports;
mod preparation;
mod progress;
mod runtime;
mod supervisor;
#[cfg(feature = "test-support")]
mod test_support;
mod tool_steps;
mod transition;

use conversation::ConversationProjection;
use std::sync::Arc;

pub use preparation::{
    AdmissionContextPort, AdmissionModelCatalogPort, AdmissionModelCatalogSnapshot,
    AdmissionModelMetadata, ContextAssembly, ContextSection, DefaultTurnPreparation,
};

pub use command::{
    CommandMessage, CommandModelSelection, CommandTrigger, ResumeCommand, RouteCandidate,
    RouteIdentity, RouteState, RunCommand, TurnCommand, WakeCommand,
};
pub use contracts::{
    AgentLoopResult, AttemptFailure, AttemptHistory, ContentRef, ContinuationBudgetTransition,
    DeliveryOutbox, DeliveryStatus, ExecutionRoute, FailureDisposition, FailureRecord,
    FinalDisposition, FinalPayload, ModelRoundAcceptanceWrite, ModelRoundKey, ModelRouteEvent,
    ModelRouteEventKind, ModelRouteEventWrite, ModelRouteWrite, PreparedTurn, ProgressEvent,
    ProgressWrite, RouteEventStatus, StateExecutionClaim, StopPersistenceOutcome, SuspensionReason,
    TerminalOutcome, TurnCheckpoint, TurnRecord, TurnSemanticState, TurnTransition, WakeIdentity,
};
pub use ports::{
    AgentLoop, AgentLoopError, AgentLoopProgress, CanonicalMessageStore, HostDependencies,
    PortFuture, PreparedConversation, ProgressEventRepository, SettledTurn, StorageReadiness,
    TransitionCommitError, TurnStore,
};
pub(crate) use ports::{PreparedExecution, TurnPreparation};

use crate::btcc::{
    AdmissionKind, BtccError, ProgressDestination, TurnOutcome, TurnOutcomeKind, TurnRequest,
};
pub(crate) use host::Coordinator;
use runtime::TurnRuntime;
use supervisor::TurnExecutionSupervisor;

/// What the turn runtime is assembled from.
pub struct TurnFacadeDependencies {
    pub preparation: Arc<dyn TurnPreparation>,
    pub store: Arc<dyn TurnStore>,
    pub agent: Arc<dyn AgentLoop>,
    pub messages: Arc<dyn CanonicalMessageStore>,
    pub progress: Arc<dyn ProgressEventRepository>,
    pub readiness: Arc<dyn StorageReadiness>,
    pub host: Arc<dyn HostDependencies>,
}

pub(super) struct TurnFacade {
    preparation: Arc<dyn TurnPreparation>,
    store: Arc<dyn TurnStore>,
    progress: Arc<dyn ProgressEventRepository>,
    runtime: TurnRuntime,
}

impl TurnFacade {
    pub(super) fn new(dependencies: &TurnFacadeDependencies) -> Self {
        let supervisor = TurnExecutionSupervisor::default();
        Self {
            preparation: dependencies.preparation.clone(),
            store: dependencies.store.clone(),
            progress: dependencies.progress.clone(),
            runtime: TurnRuntime::new(
                dependencies.store.clone(),
                dependencies.agent.clone(),
                dependencies.messages.clone(),
                dependencies.progress.clone(),
                dependencies.readiness.clone(),
                supervisor,
            ),
        }
    }

    /// Marks the turn's history as its stored record says, whatever the run did.
    async fn mark_stored_outside(
        &self,
        turn_id: &str,
        conversation: &dyn PreparedConversation,
    ) -> Result<Option<bool>, BtccError> {
        let outside = self
            .store
            .find_turn(turn_id)
            .await?
            .and_then(|turn| conversation_outside(&turn.context));
        if let Some(read_only) = outside {
            conversation.mark_outside(read_only).await?;
        }
        Ok(outside)
    }

    #[tracing::instrument(name = "turn.run", skip_all, fields(trace_root = true, chat_id = %request.peer.id, turn_id = %request.turn_id, model = tracing::field::Empty, status = tracing::field::Empty), err)]
    pub(super) async fn run(&self, request: TurnRequest) -> Result<TurnOutcome, BtccError> {
        let execution = self.preparation.prepare(request).await?;
        let prepared = &execution.turn;
        let admitted = self.store.find_turn(&prepared.request.turn_id).await?;
        let model = match &prepared.command {
            TurnCommand::Run(command) => Some(&command.model_selection.selection.model),
            TurnCommand::Wake(command) => Some(&command.model_selection.selection.model),
            TurnCommand::Resume(_) => admitted.as_ref().map(|turn| &turn.model_selection.model),
        };
        if let Some(model) = model {
            tracing::Span::current().record("model", model);
        }
        let destination = progress_destination(admitted.as_ref(), &prepared.request);
        let run = self
            .runtime
            .run_prepared(prepared, execution.conversation.as_ref(), destination)
            .await;
        // A failed run keeps its marks too, and keeps its own error.
        let turn_id = &prepared.request.turn_id;
        let marked = self
            .mark_stored_outside(turn_id, execution.conversation.as_ref())
            .await;
        let (mut outcome, _runtime_fresh) = match run {
            Ok(run) => run,
            Err(error) => {
                if let Err(e) = marked {
                    log_mark(turn_id, &e);
                }
                return Err(error);
            }
        };
        let outside = marked?;
        outcome.admission = Some(if prepared.is_fresh {
            AdmissionKind::Fresh
        } else {
            AdmissionKind::Replay
        });
        match &outcome.result {
            TurnOutcomeKind::Delivered(_) | TurnOutcomeKind::AlreadyDelivered(_) => {
                if let TurnOutcomeKind::Delivered(value) = &outcome.result
                    && (value.runtime_failure.is_some()
                        || value.execution_outcome == Some(crate::btcc::ExecutionOutcome::Failed))
                {
                    tracing::error!(
                        category = "turn",
                        event = "turn.failed",
                        "Turn execution failed"
                    );
                }
                execution
                    .conversation
                    .complete(outcome.clone(), outside)
                    .await?;
                if let Err(e) = self.close_settled(&prepared.request.session_id).await {
                    log_close(&prepared.request.turn_id, &e);
                }
            }
            TurnOutcomeKind::Cancelled { .. } | TurnOutcomeKind::AlreadyCancelled { .. } => {
                execution.conversation.cancel().await?;
                if let Err(e) = self.close_settled(&prepared.request.session_id).await {
                    log_close(&prepared.request.turn_id, &e);
                }
            }
            _ => {}
        }
        Ok(outcome)
    }

    async fn close_settled(&self, session_id: &str) -> Result<(), BtccError> {
        loop {
            let settled = self.store.settled_turns(session_id).await?;
            if settled.is_empty() {
                return Ok(());
            }
            self.preparation.close_settled(session_id, &settled).await?; // conversation first
            self.store.close_settled(settled).await?; // BTCC last; recovery retries a gap
        }
    }

    async fn recover_answered(&self) -> Result<(), BtccError> {
        for session in self.store.waiting_sessions().await? {
            if let Err(e) = self.close_settled(&session).await {
                log_close(&session, &e);
            }
        }
        Ok(())
    }

    /// Closes a committed turn on permanent hydration failure and reports no committed reply.
    pub(super) async fn reply_committed(&self, turn_id: &str) -> Result<bool, BtccError> {
        let turn = match self.store.find_turn(turn_id).await {
            Err(error) if error.is_permanent() => {
                self.store.close_undeliverable(turn_id).await?;
                return Ok(false);
            }
            result => result?,
        };
        Ok(turn.is_some_and(|turn| {
            matches!(
                turn.semantic_state,
                TurnSemanticState::DeliveryCommitted | TurnSemanticState::Delivered
            ) && turn.final_payload.is_some()
                && !matches!(
                    turn.context
                        .pointer("/executionPolicy/role")
                        .and_then(serde_json::Value::as_str),
                    Some("steward" | "worker")
                )
        }))
    }

    pub(super) async fn stop(&self, turn_id: &str) -> Result<TurnOutcome, BtccError> {
        let outcome = self.runtime.stop(turn_id).await?;
        if matches!(
            &outcome.result,
            TurnOutcomeKind::Cancelled { .. } | TurnOutcomeKind::AlreadyCancelled { .. }
        ) {
            let turn = match self.store.find_turn(turn_id).await {
                // The Stop was persisted before admission. No turn or progress
                // destination will be created, but its cancellation is final.
                Ok(None) => return Ok(outcome),
                Ok(Some(turn)) if turn.semantic_state == TurnSemanticState::Cancelled => turn,
                _ => {
                    return if matches!(&outcome.result, TurnOutcomeKind::Cancelled { .. }) {
                        Ok(fenced(turn_id))
                    } else {
                        Ok(outcome)
                    };
                }
            };
            // The run was cut before this Stop was durable, so it ended without closing its
            // conversation turn; a run still executing closes it itself.
            if !self.runtime.executing(turn_id)
                && let Err(e) = self
                    .preparation
                    .close_settled(
                        &turn.session_id,
                        &[SettledTurn {
                            turn_id: turn_id.to_owned(),
                            answer_turn_id: None,
                            outside: conversation_outside(&turn.context),
                        }],
                    )
                    .await
            {
                log_close(turn_id, &e);
            }
            if let Err(e) = self.close_settled(&turn.session_id).await {
                log_close(turn_id, &e);
            }
            let destination = match turn.progress_destination.clone() {
                Some(value) => Some(value),
                None => self.progress.first_destination(turn_id).await?,
            };
            let Some(destination) = destination else {
                return Ok(fenced(turn_id));
            };
            if let Some(continuation) = &turn.authority_continuation {
                for event in super::agent_loop::authority_cancellation_events(continuation).await? {
                    self.progress
                        .append(ProgressWrite {
                            session_id: turn.session_id.clone(),
                            turn_id: turn.turn_id.clone(),
                            destination: destination.clone(),
                            event,
                        })
                        .await?;
                }
            }
            self.progress
                .append(ProgressWrite {
                    session_id: turn.session_id,
                    turn_id: turn.turn_id,
                    destination,
                    event: super::progress::project(ProgressEvent::Cancelled),
                })
                .await?;
        }
        Ok(outcome)
    }
}

fn log_mark(turn_id: &str, error: &BtccError) {
    butler_core::diagnostic!(
        "warning: outside mark failed for {}: {}",
        turn_id,
        error.code()
    );
}

fn log_close(turn_id: &str, error: &BtccError) {
    butler_core::diagnostic!(
        "warning: settled close failed for {}: {}",
        turn_id,
        error.code()
    );
}

fn fenced(turn_id: &str) -> TurnOutcome {
    TurnOutcome {
        result: TurnOutcomeKind::FencedPendingPersistence {
            turn_id: turn_id.to_owned(),
        },
        admission: None,
    }
}

fn progress_destination(
    admitted: Option<&TurnRecord>,
    request: &TurnRequest,
) -> ProgressDestination {
    let mut destination = admitted
        .and_then(|turn| turn.progress_destination.clone())
        .or_else(|| request.progress_destination.clone())
        .unwrap_or_else(|| ProgressDestination {
            transport: request.transport.clone(),
            account_id: request.account_id.clone(),
            peer: request.peer.clone(),
            reply_to_message_id: request.message.id.clone(),
            app_queue_claim_id: request.app_queue_claim_id.clone(),
        });
    if request.app_queue_claim_id.is_some() {
        destination.app_queue_claim_id = request.app_queue_claim_id.clone();
    }
    destination
}

pub(crate) fn assemble(dependencies: &TurnFacadeDependencies) -> Arc<Coordinator> {
    let host = dependencies.host.clone();
    Arc::new(Coordinator::new(
        Arc::new(TurnFacade::new(dependencies)),
        host,
    ))
}

impl Coordinator {
    pub(crate) async fn run_turn(
        self: &Arc<Self>,
        request: TurnRequest,
    ) -> Result<TurnOutcome, BtccError> {
        self.run(request).await
    }

    pub(crate) async fn stop_turn(
        self: &Arc<Self>,
        turn_id: &str,
    ) -> Result<TurnOutcome, BtccError> {
        self.stop(turn_id).await
    }

    pub(crate) async fn close_host(self: &Arc<Self>) -> Result<(), BtccError> {
        self.close().await
    }
}

fn conversation_outside(context: &serde_json::Value) -> Option<bool> {
    if opened_outside(context) {
        Some(false)
    } else if context["readOutside"] == true && outside_run(context).is_none() {
        Some(true)
    } else {
        None
    }
}
