//! Durable Work closeout adapter for the actual guided Turn.
//!
//! Work state always comes from the bound durable service. A tool's `ok` bit
//! only triggers a re-read; it never grants report authority by itself.

mod capability_recovery;
mod closeout;
mod decision;

use butler_core::tool_protocol::ToolName;
use std::sync::Arc;

use butler_turn::btcc::{
    AcceptedWorkResult, BatchDisposition, BtccError, CandidateDisposition, DurableWorkService,
    DurableWorkStatus, GuidedInvocation, GuidedPhaseSelection, ModelRoundToolCall, PortFuture,
    ToolResult, WorkFinalState, WorkPort, WorkStatus, WorkTurnScope, WorkView,
};

pub(crate) struct GuidedWorkAdapter {
    service: Arc<DurableWorkService>,
    subsessions: butler_turn::btcc::SqliteSubsessionRepository,
    scope: WorkTurnScope,
    tracking_mode: String,
    response_language: String,
    original_request: String,
    delegated: bool,
    /// The request came from outside, so it does not choose the reply's language.
    outside_request: bool,
    capability_recovery: Option<capability_recovery::CapabilityRecovery>,
}

impl GuidedWorkAdapter {
    pub(crate) fn new(
        service: Arc<DurableWorkService>,
        scope: WorkTurnScope,
        tracking_mode: String,
        subsessions: butler_turn::btcc::SqliteSubsessionRepository,
        response_language: String,
        original_request: String,
        delegated: bool,
    ) -> Result<Self, BtccError> {
        Ok(Self {
            service,
            subsessions,
            scope,
            tracking_mode,
            response_language,
            original_request,
            delegated,
            outside_request: false,
            capability_recovery: None,
        })
    }

    pub(crate) fn with_outside_request(mut self, outside: bool) -> Self {
        self.outside_request = outside;
        self
    }

    pub(crate) fn with_capability_recovery(
        mut self,
        phase: &GuidedPhaseSelection,
        journal: Arc<butler_turn::btcc::ToolJournalRepository>,
    ) -> Self {
        self.capability_recovery = capability_recovery::CapabilityRecovery::new(
            &self.original_request,
            &phase.authorized_names,
            &phase.execution_policy.role,
            journal,
        );
        self
    }

    async fn waiting_for_child(
        &self,
        calls: &[ModelRoundToolCall],
        results: &[ToolResult],
    ) -> Result<bool, BtccError> {
        let Some((call, result)) = calls.last().zip(results.last()) else {
            return Ok(false);
        };
        if call.name != result.name {
            return Ok(false);
        }
        let field = |name| {
            result
                .output
                .as_ref()
                .and_then(|output| output.field(name).ok().flatten())
        };
        let requested = match ToolName::parse(call.name.as_str()) {
            Some(ToolName::WaitForWorker) => result.ok,
            Some(ToolName::DelegateToSteward) => {
                result.ok || field("wait_for_child") == Some("true")
            }
            _ => false,
        };
        if !requested {
            return Ok(false);
        }
        self.has_active_child().await
    }

    async fn has_active_child(&self) -> Result<bool, BtccError> {
        let unfinished = self
            .subsessions
            .has_active_child(self.scope.session_id.clone())
            .await?;
        // Results commit with a durable outbox entry. The session's active queue
        // claim keeps their continuation queued until this execution settles,
        // including a child completing after this read but before suspension.
        #[cfg(feature = "e2e-fixtures")]
        if unfinished {
            butler_turn::btcc::pause_for_test("child_wait_checked", &self.scope.turn_id).await;
        }
        Ok(unfinished)
    }

    async fn recovery_instruction(&self) -> Result<Option<String>, BtccError> {
        if let Some(recovery) = &self.capability_recovery {
            return recovery.take_instruction(&self.scope.turn_id).await;
        }
        Ok(None)
    }

    async fn bound(&self) -> Result<Option<WorkView>, BtccError> {
        self.service
            .bound_work_for_turn(self.scope.turn_id.clone())
            .await
    }

    fn check_turn(&self, invocation: GuidedInvocation<'_>) -> Result<(), BtccError> {
        if invocation.turn.turn_id == self.scope.turn_id
            && invocation.turn.session_id == self.scope.session_id
        {
            Ok(())
        } else {
            Err(BtccError::relayed(
                "guided_work_scope_mismatch",
                "Guided Work scope changed",
            ))
        }
    }

    async fn candidate(&self, text: &str) -> Result<CandidateDisposition, BtccError> {
        if let Some(instruction) = self.recovery_instruction().await? {
            return Ok(CandidateDisposition::Continue {
                reason: instruction,
                detail: String::new(),
            });
        }
        if self.tracking_mode == "none" {
            return Ok(CandidateDisposition::Accepted(None));
        }
        let bound = self.bound().await?;
        if let Some(work) = &bound
            && self
                .service
                .steward_owns_work(self.scope.session_id.clone(), work.work_id.clone())
                .await?
        {
            return Ok(CandidateDisposition::Accepted(None));
        }
        if let decision::ReportDecision::Continue(observation) =
            decision::decide(bound.as_ref(), &self.scope.turn_id, bound.is_some())?
        {
            let Some(bound) = bound.as_ref() else {
                return Ok(CandidateDisposition::Accepted(None));
            };
            self.service
                .claim_closeout_correction(butler_turn::btcc::ClaimCloseoutCorrectionInput {
                    scope: self.scope.clone(),
                    work_id: bound.work_id.clone(),
                })
                .await?;
            let action_progress = bound
                .action_progress
                .iter()
                .map(|action| format!("{}: {:?}", action.action_key, action.status))
                .collect::<Vec<_>>()
                .join(", ");
            return Ok(CandidateDisposition::Continue {
                reason: observation.into(),
                detail: format!(
                    "Current Work: {}; status: {:?}; execution_mode: {:?}; action progress: {action_progress}. Call record_work_disposition with work_id, disposition (completed or blocked), summary, action_updates, remaining_actions and followups. A blocked result must name the real blocker in next_condition; otherwise continue execution or wait for pending children.",
                    bound.work_id,
                    bound.status,
                    bound
                        .current_plan
                        .as_ref()
                        .and_then(|plan| plan.execution_mode)
                ),
            });
        }
        let Some(bound) = bound else {
            return Ok(CandidateDisposition::Accepted(None));
        };
        if bound
            .latest_disposition
            .as_ref()
            .is_some_and(|item| item.runtime_owned_open)
        {
            Ok(CandidateDisposition::Accepted(Some(closeout::notice(
                self, text,
            ))))
        } else {
            Ok(CandidateDisposition::Accepted(None))
        }
    }

    async fn reconcile_text(&self, text: &str) -> Result<String, BtccError> {
        if self.tracking_mode == "none" {
            return Ok(text.into());
        }
        let bound = self.bound().await?;
        let Some(bound) = bound else {
            return Ok(text.into());
        };
        if self
            .service
            .steward_owns_work(self.scope.session_id.clone(), bound.work_id.clone())
            .await?
        {
            return Ok(text.into());
        }
        if decision::fresh(Some(&bound), &self.scope.turn_id)? {
            return Ok(
                if bound
                    .latest_disposition
                    .as_ref()
                    .is_some_and(|item| item.runtime_owned_open)
                {
                    closeout::notice(self, text)
                } else {
                    text.into()
                },
            );
        }
        closeout::settle_open(self, &bound, text).await
    }
}

impl WorkPort for GuidedWorkAdapter {
    fn after_batch<'a>(
        &'a self,
        invocation: GuidedInvocation<'a>,
        calls: &'a [ModelRoundToolCall],
        results: &'a [ToolResult],
        _: u32,
    ) -> PortFuture<'a, BatchDisposition> {
        Box::pin(async move {
            self.check_turn(invocation)?;
            let final_disposition = calls
                .last()
                .is_some_and(|call| call.name == ToolName::RecordWorkDisposition)
                && results.last().is_some_and(|result| {
                    result.ok && result.name == ToolName::RecordWorkDisposition
                });
            if self.waiting_for_child(calls, results).await? {
                return Ok(BatchDisposition::Wait);
            }
            if !final_disposition {
                return Ok(BatchDisposition::Continue);
            }
            if let Some(recovery) = &self.capability_recovery
                && recovery.waiting(&self.scope.turn_id).await?
            {
                return Ok(BatchDisposition::Continue);
            }
            let bound = self.bound().await?;
            Ok(
                if matches!(
                    decision::decide(bound.as_ref(), &self.scope.turn_id, bound.is_some())?,
                    decision::ReportDecision::Report(_)
                ) && bound.is_some()
                {
                    BatchDisposition::FinalReport
                } else {
                    BatchDisposition::Continue
                },
            )
        })
    }

    fn awaits_children<'a>(&'a self, invocation: GuidedInvocation<'a>) -> PortFuture<'a, bool> {
        Box::pin(async move {
            self.check_turn(invocation)?;
            if !self.delegated {
                return Ok(false);
            }
            self.has_active_child().await
        })
    }

    fn review_candidate<'a>(
        &'a self,
        invocation: GuidedInvocation<'a>,
        text: &'a str,
        _: u32,
    ) -> PortFuture<'a, CandidateDisposition> {
        Box::pin(async move {
            self.check_turn(invocation)?;
            match self.candidate(text).await {
                Err(error) if closeout::publication_failure(&error) => {
                    Ok(CandidateDisposition::Continue {
                        reason: format!(
                            "Work publication did not complete: {}. Inspect the current Work and effect state, reconcile any uncertain effects, then record a truthful disposition before reporting.",
                            error.message()
                        ),
                        detail: String::new(),
                    })
                }
                result => result,
            }
        })
    }

    fn reconcile<'a>(
        &'a self,
        invocation: GuidedInvocation<'a>,
        content: &'a str,
    ) -> PortFuture<'a, String> {
        Box::pin(async move {
            self.check_turn(invocation)?;
            match self.reconcile_text(content).await {
                Err(error) if closeout::publication_failure(&error) => Ok(content.into()),
                result => result,
            }
        })
    }

    fn final_state<'a>(
        &'a self,
        invocation: GuidedInvocation<'a>,
    ) -> PortFuture<'a, WorkFinalState> {
        Box::pin(async move {
            self.check_turn(invocation)?;
            let bound = self.bound().await?;
            Ok(WorkFinalState {
                status: bound.as_ref().map(|work| match work.status {
                    DurableWorkStatus::Open => WorkStatus::Open,
                    DurableWorkStatus::Completed => WorkStatus::Completed,
                    DurableWorkStatus::Blocked => WorkStatus::Blocked,
                    DurableWorkStatus::Abandoned => WorkStatus::Abandoned,
                }),
                has_work: bound.is_some(),
            })
        })
    }

    fn accepted_result<'a>(
        &'a self,
        invocation: GuidedInvocation<'a>,
    ) -> PortFuture<'a, Option<AcceptedWorkResult>> {
        Box::pin(async move {
            self.check_turn(invocation)?;
            let bound = self.bound().await?;
            Ok(
                match decision::decide(bound.as_ref(), &self.scope.turn_id, false)? {
                    decision::ReportDecision::Report(result) => result,
                    decision::ReportDecision::Continue(_) => None,
                },
            )
        })
    }
}
