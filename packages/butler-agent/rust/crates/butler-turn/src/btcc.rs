//! BTCC, the turn engine: one message in, one durable assistant turn out.
//!
//! Gateway and host composition may run or stop a Turn. Durable state, model
//! execution, delivery, and supervision remain private children of this module.

mod answer_drafts;
pub use answer_drafts::AnswerDraftPublisher;
mod access;
pub mod agent_loop;
mod authority;
mod capability_handoff;
mod thinking;
mod tool_arguments;
pub use authority::questions::{
    AnsweredQuestion, OptionKind, QuestionBinding, QuestionKind, QuestionOption, UserQuestion,
    UserQuestionAnswer, UserQuestionResponse, UserQuestions, question_request_ref,
    question_slot_request_ref,
};
pub use capability_handoff::{CapabilityHandoff, CapabilityHandoffCode, RequestedCapabilityAction};
pub use thinking::set_capture as set_thinking_capture;
pub use tool_arguments::{
    decode_object, normalize_direct_arguments, normalize_then_validate, validate_native_arguments,
};
mod continuation_budget;
mod contracts;
pub mod effects;
mod error;
mod execution_controls;
mod guided_budget;
mod guided_turn;
mod identity;
pub mod model_route;
mod progress;
pub mod storage;
mod subsessions;
mod task_graph_identity;
pub use storage::{
    TaskGraphChildRecord, TaskGraphRecords, TaskGraphReviewRecord, TaskGraphScope,
    TaskGraphWorkRecord, subsession_result_id,
};
pub use task_graph_identity::{decode as decode_task_graph_id, encode as encode_task_graph_id};
mod turn;
pub use turn::{
    opened_outside, outside_run, read_outside_answer, runtime_failure_message, user_schedule,
    user_typed,
};
mod work;

use std::sync::Arc;

pub use access::rules::{
    CommandRule, FolderEntry, PermissionRuleRow, PermissionRules, RuleEffect, RuleVerdict,
    allow_kind, apply_allow, file_ask_governs, folder_rule_kind, hidden_by_ask, joins_commands,
    proposal_shape, rule_verdict, winning_ask,
};
pub use access::{
    AccessDecision, AccessRequest, ApprovalExemptAction, CapabilityKind, CommandSandbox,
    DenyReason, FullOnlyAction, GrantUse, PLAN_MODE_REFUSAL, TargetScope, TurnTaint, decide,
    needs_scope, outside_request_is_long, same_origin, stored_binding_access_mode, types_text,
    web_read_carries_data, web_search_carries_data,
};
pub use contracts::{
    AcceptedWorkResult, AcceptedWorkStatus, AccessMode, AdmissionKind, AlreadyDeliveredOutcome,
    ArtifactKind, AttachmentKind, AttachmentRef, BACKGROUND_TRANSPORT, ChangedFileLine,
    ChangedFileSummary, ChangedLineKind, DeliveredOutcome, ExecutionOutcome, FinalArtifact,
    ModelIdentity, Peer, PeerKind, ProgressDestination, ReasoningEffort, RuntimeFailure, Sender,
    SessionRole, StopRequest, TurnMessage, TurnOutcome, TurnOutcomeKind, TurnRequest, TurnRoute,
    TurnTrigger, WorkStatus,
};
pub use error::{BtccCode, BtccError, BtccSource};

pub use turn::{
    AdmissionContextPort, AdmissionModelCatalogPort, AdmissionModelCatalogSnapshot,
    AdmissionModelMetadata, AgentLoop, AgentLoopError, AgentLoopProgress, AgentLoopResult,
    ContentRef, ContextAssembly, ContextSection, ContinuationBudgetTransition,
    DefaultTurnPreparation, DeliveryOutbox, ExecutionRoute, FinalDisposition, HostDependencies,
    ModelRoundAcceptanceWrite, ModelRoundKey, ModelRouteEventWrite, ModelRouteWrite, PortFuture,
    PreparedConversation, ProgressEvent, SettledTurn, StateExecutionClaim, SuspensionReason,
    TerminalOutcome, TurnCheckpoint, TurnFacadeDependencies, TurnRecord, TurnSemanticState,
    TurnStore, WakeIdentity,
};
pub use turn::{
    AttemptFailure, AttemptHistory, CanonicalMessageStore, DeliveryStatus, FailureDisposition,
    FailureRecord, FinalPayload, ModelRouteEvent, ModelRouteEventKind, PreparedTurn,
    ProgressEventRepository, ProgressWrite, RouteEventStatus, StopPersistenceOutcome,
    StorageReadiness, TransitionCommitError, TurnTransition,
};
pub use turn::{
    CommandMessage, CommandModelSelection, CommandTrigger, ResumeCommand, RouteCandidate,
    RouteIdentity, RouteState, RunCommand, TurnCommand, WakeCommand,
};

#[cfg(feature = "test-support")]
pub use agent_loop::NOOP_MODEL_ROUND_OBSERVER;
#[cfg(feature = "test-support")]
pub use agent_loop::OperationResultReference;
pub use agent_loop::SUBSESSION_PARENT_DIRECTION;
pub use agent_loop::{
    ActivityGroup, AnswerBlocksStreamPort, AuthorityDecision, AuthorityLoopContinuation,
    AuthorityPort, BatchDisposition, BoundGuidedTurn, BoundedContinuationEnvelope,
    BoundedEnvelopeV1, CAPABILITY_HANDOFF_HINT, CandidateDisposition, ContextMessages, ContextPort,
    ContextProjection, ContextProjectionError, ContextProjectionInput,
    ContextProjectionRebaseIdentity, ContextProjectionRebaseV1, ContextRebase,
    ExactResultReplaySelection, FinalSynthesis, GuidedActivityBinding, GuidedActivitySnapshot,
    GuidedHookBinding, GuidedInvocation, GuidedPolicyDependencies, GuidedPresentation,
    GuidedTurnFactory, GuidedTurnInputs, GuidedTurnStart, JournalCloseout, JournalPort, LoopPhase,
    ModelRoundError, ModelRoundMessage, ModelRoundObserver, ModelRoundPort, ModelRoundRequest,
    ModelRoundResult, ModelRoundRole, ModelRoundTool, ModelRoundToolCall, ModelStop,
    OperationResultMessageReferences, OperationResultReplayFactory, OperationResultRuntime,
    OperationResultRuntimeFactory, OperationResultScope, PendingTool, ProductionAgentLoop,
    PromptImages, PromptPort, ProviderBodyAdmissionPort, ProviderIdentity, ProviderStreamObserver,
    RenderedGuidedPrompt, ReplayMode, RollingContextV1, RoundRequestOptions, SemanticTurn,
    SteeringObservation, StreamRelay, TextCallDisposition, ToolCallOrigin, ToolChoice,
    ToolExecutionError, ToolOutcome, ToolPort, ToolResult, ToolSurface, TurnContextProjection,
    TurnSteeringPort, UsageAttribution, VerifiedImagePayloadPort, WorkFinalState, WorkPort,
    latest_work_anchor_indices,
};
pub use agent_loop::{
    AdmittedModelSelection, ButlerContext, EmptyResponsePolicy, ExecutionPolicy, TrackingMode,
};
pub use agent_loop::{
    AgyModel, CliProgram, ExternalAgentLoop, ExternalClassifyOutcome, ExternalCliProbe,
    ExternalCliProbeStatus, ExternalToolDescriptor, ExternalTurnError, ExternalTurnRegistry,
    GatewayBaseUrlProvider, OneShotAnswer, OneShotError, OneShotRequest, OneShotRunner, agy_models,
    cli_program, external_cli_label, external_cli_min_version, nested_post_tool, nested_pre_tool,
    probe_external_cli, refresh_agy_models, refresh_cli_search_path,
};
pub use authority::approval::{
    ApprovalActionKind, ApprovalTarget, ApprovalTargetKind, AuthorityApproval,
};
pub use authority::contracts::folder_offer::FolderOffer;
pub use authority::contracts::{
    AuthorityAdmissionInput, AuthorityAdmissionResult, AuthorityDecisionInput, AuthorityError,
    AuthorityExecutionInput, AuthorityOutcomeInput, AuthorityRequestProjection,
    AuthorityScopeProjection, AuthorityStoredExecution, PrincipalAuthority, RequestDecision,
    RequestOutcome,
};
pub use continuation_budget::{
    TurnContinuationAdmission, TurnContinuationBudgetEvent, TurnContinuationBudgetLimits,
    TurnContinuationBudgetState, TurnContinuationBudgetTerminal,
    TurnContinuationBudgetTerminalReason, select_turn_continuation_budget,
};
pub use effects::contracts::{
    Access as EffectAccess, AdapterOutcome, BlockerRelation, EffectAdapter, EffectAdapterError,
    EffectBlocker, EffectError, EffectFailure, EffectFuture, EffectJournal, EffectOutcome,
    EffectRecord, EffectStatus, ExecuteEffect, PlanBinding, PreparedEdit, PreparedEditEntry,
    PreparedWrite, RecoveryHint, RegisteredEditPort, RegisteredWritePort,
};
pub use effects::effect_input_sha256;
pub use effects::workspace_edit::{
    WorkspaceFileEditEffectAdapter, batch_target as workspace_edit_batch_target,
};
pub use effects::workspace_file::{WorkspaceFileEffectAdapter, normalized_workspace_effect_path};
pub use effects::{EffectService, accepted_plan_effect_id};
pub use execution_controls::{
    ControlResolution, ControlSource, ExecutionControls, ModelFallback, OUTSIDE_STEP_ORIGIN,
    ScheduleBrowserOptions, ScheduleRunContext, SubsessionResultContext, TurnOptions,
    TurnRunLimits, VerifiedExecutionControls, turn_options,
};
pub use guided_budget::{GuidedContinuationBudgetFactory, TurnContinuationBudgetPort};
pub use guided_turn::{
    GuidedAuthorityDecision, GuidedCatalogRead, GuidedCatalogSnapshot, GuidedPhase,
    GuidedPhaseInput, GuidedPhaseSelection, GuidedPreparationError, GuidedWork, LedgerEffects,
    PolicyRole, SurfaceMode, guided_authority_loop_decision, load_guided_turn_work,
    project_turn_access_mode, select_phase, work_scope_for_turn,
};
pub use model_route::{
    ContextMeasurement, ContextSizing, ContextSizingRequest, GuidedSourceRevision,
    ModelRequestAdmissionCode, ModelRequestAdmissionError, ModelRequestContextPlan,
    ModelRouteRetryConfig, ProviderRequestError, RequestContextAdmission,
    RequestContextMeasurement, TurnModelExecutionFactory,
};
pub use progress::{EventVisibility, RuntimeTurnEventInput};
pub use storage::{
    BtccRepositories, BtccStorage, BtccStorageConfig, ChildRepairCandidates,
    CommittedProgressEvent, ContextCompactionRecord, ContextCompactionRepository,
    ContextDocumentRead, CorrectionOutcome, ExactProjectWorkResultAuthority,
    ExactProjectWorkResultIdentity, ExactProjectWorkResultVerification,
    OperationResultReferenceInput, OperationResultRepository, ParentResultRoute,
    PersistedWorkTurnScope, ProcessLiveness, ProjectWorkResultAuthorityFactory,
    ProjectWorkResultAuthorityLocation, PurgeCapture, RuntimeOwnerIdentity, SessionPlanObservation,
    SessionWorkRepository, SqliteProjectWorkRuntime, SqlitePurgeRepository,
    SqliteSubsessionRepository, StorageActivation, StorageCode, StorageEffectJournal, StorageError,
    StorageProfile, StorageProgressPublication, StoredSubsessionDelegation,
    StoredSubsessionDirection, SubsessionCreate, ToolJournalCall, ToolJournalCloseoutRow,
    ToolJournalFinish, ToolJournalFinishStatus, ToolJournalRecord, ToolJournalRepository,
    ToolJournalSignature, ToolJournalStart, WorkStatusObservation, begin_storage_startup,
    bootstrap_fresh_storage, read_activated_storage_manifest, run_startup_correction, stop_within,
    storage_error_is_corruption, storage_scan_delay, validate_storage_background,
};
pub use storage::{
    ChildEnvelope, ChildRole, DispatchIntent, DispatchMetadata, EnvelopeMessage, EnvelopePeer,
    EnvelopeRaw, EnvelopeRouting, EnvelopeSender, NativeStewardContext, PacketExecutionMode,
    PacketPlanAction, PacketWorkerProfile, ParentResultInput, ParentWorkRef, StewardResultInput,
    SubsessionPacket, WorkerResultInput,
};
#[cfg(feature = "test-support")]
pub use storage::{ContextDocumentInput, TestStorageFixture, test_prepared_turn};
pub use subsessions::{
    ChildLiveWork, ChildRepair, InheritedReading, InterruptedSubsessionEvent, OpenSubtask,
    StewardDelegationRequest, SubsessionCancelRequest, SubsessionChildQueue,
    SubsessionDirectionRequest, SubsessionEnqueue, SubsessionResumeRequest, SubsessionService,
    SubtaskState, WorkerDelegationRequest, WorkerProfile, WorkerProfileReader,
};
pub use work::WorkStatus as DurableWorkStatus;
pub use work::policy::{
    accepted_current_result_review, allowed_next_work_stages, disposition_material_fingerprint,
};
pub use work::{
    ActionProgress, ActionStatus, Checkpoint, CheckpointInput, ClaimCloseoutCorrectionInput,
    ContinueWorkInput, CorrectionScope, DispositionActionUpdate, DispositionInput,
    DispositionStatus, DurableWorkService, ExecutionMode, PLAN_INTENT_LINES, PlanAction,
    ReplacePlanInput, ReviewInput, ReviewSubject, ReviewVerdict, RuntimeOwnedOpenGeneration,
    StartWorkInput, WorkContext, WorkDisposition, WorkOrigin, WorkPlan, WorkReview, WorkScope,
    WorkStage, WorkTurnScope, WorkView,
};
pub use work::{
    CheckpointCommand, ContinueWorkCommand, DispositionCommand, DurableWorkRepository,
    LegacyImport, LegacyProjectWorkRecord, LegacyProjectWorkReferencedRecord,
    LegacyProjectWorkSource, LegacyProjectWorkSourceSnapshot, ProjectWorkBinding,
    ProjectWorkCapturedMaterial, ProjectWorkCommittedResultInput,
    ProjectWorkDispositionPreparation, ProjectWorkLegacyInput, ProjectWorkLegacyObserveInput,
    ProjectWorkLegacyRuntime, ProjectWorkLegacySnapshot, ProjectWorkLocateInput,
    ProjectWorkMaterialBlocker, ProjectWorkMaterialInput, ProjectWorkMaterialSnapshot,
    ProjectWorkObserveWork, ProjectWorkObserveWorks, ProjectWorkOperationIdentity,
    ProjectWorkOperationKind, ProjectWorkResultRuntime, ProjectWorkRuntimeProjection,
    ReplacePlanCommand, ResolvedProjectWorkScope, ReviewCommand, StartWorkCommand,
};
pub use work::{
    PlanSubject, TaskContract, TaskInput, TaskInputUse, TaskOutput, TaskOwnership, TaskScope,
    WorkTask, task_path, task_path_contains,
};

/// The SHA-256 hex digest used for BTCC identities.
pub fn digest_identity(value: &str) -> String {
    identity::digest(value)
}

/// The material snapshot of a project Work (what a disposition is decided on).
pub fn build_project_work_material_snapshot(
    work: &WorkView,
    fingerprint: String,
    effect_watermark: Option<String>,
    blockers: Vec<ProjectWorkMaterialBlocker>,
) -> Result<ProjectWorkMaterialSnapshot, BtccError> {
    storage::project_work_material_snapshot(work, fingerprint, effect_watermark, blockers)
        .map_err(BtccError::from)
}

/// Runs and stops turns through the turn coordinator.
#[derive(Clone)]
pub struct Btcc {
    inner: Arc<turn::Coordinator>,
}

impl Btcc {
    /// Runs a turn to delivery, suspension or cancellation; concurrent requests for the same turn share one run.
    pub async fn run_turn(&self, request: TurnRequest) -> Result<TurnOutcome, BtccError> {
        self.inner.run_turn(request).await
    }

    /// Closes waiting turns whose children are all terminal.
    pub async fn recover_answered(&self) -> Result<(), BtccError> {
        self.inner.recover_answered().await
    }

    /// Whether a session has a live turn flight, including preparation and delivery.
    pub fn has_active_session_execution(&self, session_id: &str) -> bool {
        self.inner.has_active_session_execution(session_id)
    }

    /// The turns that run in this process, including preparation and delivery.
    pub fn active_turns(&self) -> Vec<String> {
        self.inner.active_turns()
    }

    /// Keeps new replies waiting until dropped. `None` while one runs.
    pub fn hold_replies(&self) -> Option<tokio::sync::OwnedRwLockWriteGuard<()>> {
        self.inner.hold_replies()
    }

    /// Whether the turn has a committed reply for App delivery.
    pub async fn reply_committed(&self, turn_id: &str) -> Result<bool, BtccError> {
        self.inner.reply_committed(turn_id).await
    }

    /// Stops a turn and reports how it ended.
    pub async fn stop_turn(&self, request: StopRequest) -> Result<TurnOutcome, BtccError> {
        #[cfg(feature = "e2e-fixtures")]
        test_pause::reach("stop_persist", &request.turn_id).await;
        self.inner.stop_turn(&request.turn_id).await
    }

    /// Fences shutdown execution without cancelling the durable turn. Await the
    /// active run before closing dependencies; its state remains retryable.
    /// The inbound queue also calls it for every `cancel_turn` stop it holds;
    /// that record owns the durable cancellation.
    pub fn interrupt_turn(&self, turn_id: &str) {
        self.inner.interrupt_turn(turn_id);
    }
}

/// The shutdown handle of the turn coordinator.
#[derive(Clone)]
pub struct BtccHost {
    inner: Arc<turn::Coordinator>,
}

impl BtccHost {
    /// Refuses new turns, waits for active ones and closes the dependencies.
    pub async fn close(&self) -> Result<(), BtccError> {
        self.inner.close_host().await
    }
}

/// The turn runtime and its host handle.
pub struct BtccAssembly {
    pub btcc: Btcc,
    pub host: BtccHost,
}

/// Assembles the turn runtime from its dependencies.
pub fn assemble(dependencies: &TurnFacadeDependencies) -> BtccAssembly {
    let inner = turn::assemble(dependencies);
    BtccAssembly {
        btcc: Btcc {
            inner: inner.clone(),
        },
        host: BtccHost { inner },
    }
}

#[cfg(feature = "e2e-fixtures")]
mod test_pause;
#[cfg(feature = "e2e-fixtures")]
#[doc(hidden)]
pub use test_pause::reach as pause_for_test;

pub use authority::pending_asks::{PendingAsk, PendingAskChange};
pub use authority::resolve_ask::{ResolveAsk, guard as resolve_ask_guard};

mod result_projection;
pub use result_projection::ResultProjection;
