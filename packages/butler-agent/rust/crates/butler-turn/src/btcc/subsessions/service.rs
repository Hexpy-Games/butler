//! Durable subsession orchestration and role-specific result routing.

mod access;
mod child_state;
mod continued_session;
mod control;
mod delegation;
mod followup;
mod handoff_context;
#[cfg(feature = "e2e-fixtures")]
mod handoff_hold;
mod helpers;
mod instruction_context;
mod one_call;
mod outside_reading;
mod project_handoff;
mod project_settlement;
mod projection;
mod repair;
mod result_delivery;
mod resume;
mod selection;
mod subtasks;
mod task_direction;
mod task_scope;
mod worker;
mod worker_continuation;

pub use control::{SubsessionCancelRequest, SubsessionDirectionRequest, SubsessionResumeRequest};
pub use outside_reading::InheritedReading;
pub use repair::{ChildLiveWork, ChildRepair};
pub use subtasks::{OpenSubtask, SubtaskState};

use delegation::accepted_plan;
use helpers::*;

use serde_json::{Map, Value, json};
use std::sync::Arc;

use crate::btcc::BtccCode;
use crate::btcc::{
    ActionStatus, BtccError, ChildRole, DispatchIntent, DispatchMetadata, DurableWorkService,
    ExecutionMode, ParentResultRoute, PortFuture, SqliteSubsessionRepository, StartWorkInput,
    SubsessionCreate, WorkTurnScope, WorkView,
};
use crate::workspace::{OwnOptional, SessionBindingStore, SessionRole, UpsertSessionBinding};

mod endings;
mod lifecycle;
mod packets;

/// A child dispatch that was interrupted and can be recovered.
#[derive(Clone, Debug)]
pub struct InterruptedSubsessionEvent {
    pub event_id: String,
    pub message_id: String,
    pub message: String,
    pub recovery_id: String,
}

/// A child-session envelope to enqueue.
#[derive(Clone, Debug)]
pub struct SubsessionEnqueue {
    /// Passthrough: the gateway inbound envelope (dispatch or control), stored verbatim by the queue.
    pub envelope: Value,
    /// Passthrough: queue record metadata, stored verbatim by the queue.
    pub metadata: Map<String, Value>,
}

/// The inbound queue child sessions are dispatched through.
pub trait SubsessionChildQueue: Send + Sync {
    /// Enqueues a child envelope.
    fn enqueue(&self, input: SubsessionEnqueue) -> Result<(), BtccError>;
    /// The interrupted event of a child turn, if its dispatch was interrupted.
    fn interrupted_event(
        &self,
        event_id: &str,
        session_id: &str,
        turn_id: &str,
    ) -> Result<Option<InterruptedSubsessionEvent>, BtccError>;
}

/// A configured worker: its model, reasoning effort, prompt and job.
#[derive(Clone, Debug)]
pub struct WorkerProfile {
    pub id: String,
    pub label: String,
    pub enabled: bool,
    pub model_ref: String,
    pub reasoning_effort: String,
    /// Models the Worker continues on when its model fails, in order (already resolved).
    pub fallback_model_refs: Vec<String>,
    pub prompt: Option<String>,
    /// Passthrough: the configured job, opaque to BTCC.
    pub job: Value,
}

/// Reads configured worker profiles.
pub trait WorkerProfileReader: Send + Sync {
    /// The configured per-parent Worker concurrency limit.
    fn max_simultaneous_workers(&self) -> PortFuture<'_, u64> {
        Box::pin(async { Ok(10) })
    }
    /// Every configured profile.
    fn list(&self) -> PortFuture<'_, Vec<WorkerProfile>>;
    /// The profile with `profile_id`, or the default profile.
    fn read(&self, profile_id: Option<String>) -> PortFuture<'_, WorkerProfile>;
}

/// A butler's request to delegate reviewed Work to a steward.
#[derive(Clone, Debug)]
pub struct StewardDelegationRequest {
    pub parent_session_id: String,
    pub parent_turn_id: String,
    pub anchor_message_id: String,
    pub request: String,
    pub user_request: Option<String>,
    pub attachments: Vec<crate::btcc::AttachmentRef>,
    pub previous_relation_id: Option<String>,
    pub safe_title: Option<String>,
    pub model_ref: String,
    pub reasoning_effort: String,
    pub access_mode: crate::btcc::AccessMode,
    /// The unattended schedule run delegating, if any (D8).
    pub schedule_run: Option<crate::btcc::ScheduleRunContext>,
}

/// A steward's request to delegate one plan action to a worker.
#[derive(Clone, Debug)]
pub struct WorkerDelegationRequest {
    pub task: Option<crate::btcc::TaskContract>,
    pub parent_session_id: String,
    pub parent_turn_id: String,
    pub anchor_message_id: String,
    pub source_tool_call_id: String,
    pub action_key: String,
    pub objective: String,
    pub acceptance_criteria: Vec<String>,
    pub implementation_brief: String,
    pub replaces_relation_id: Option<String>,
    pub safe_title: Option<String>,
    pub profile_id: Option<String>,
    pub access_mode: crate::btcc::AccessMode,
    /// The unattended schedule run delegating, if any (D8).
    pub schedule_run: Option<crate::btcc::ScheduleRunContext>,
}

/// Orchestrates durable steward and worker subsessions and routes their results.
#[derive(Clone)]
pub struct SubsessionService {
    repository: SqliteSubsessionRepository,
    bindings: SessionBindingStore,
    queue: Arc<dyn SubsessionChildQueue>,
    profiles: Arc<dyn WorkerProfileReader>,
    work: Arc<DurableWorkService>,
    now: Arc<dyn Fn() -> String + Send + Sync>,
    worker_delegation: Arc<tokio::sync::Mutex<()>>,
    worker_cap: Arc<std::sync::atomic::AtomicU64>,
    worker_cap_error_logged: Arc<std::sync::atomic::AtomicBool>,
    changes: tokio::sync::broadcast::Sender<(String, String)>,
    data_root: std::path::PathBuf,
}

impl SubsessionService {
    /// A service over the subsession store, bindings, child queue and Work.
    pub fn new(
        repository: SqliteSubsessionRepository,
        bindings: SessionBindingStore,
        queue: Arc<dyn SubsessionChildQueue>,
        profiles: Arc<dyn WorkerProfileReader>,
        work: Arc<DurableWorkService>,
        now: Arc<dyn Fn() -> String + Send + Sync>,
        data_root: std::path::PathBuf,
    ) -> Self {
        Self {
            repository,
            bindings,
            queue,
            profiles,
            work,
            now,
            worker_delegation: Arc::new(tokio::sync::Mutex::new(())),
            worker_cap: Arc::new(std::sync::atomic::AtomicU64::new(10)),
            worker_cap_error_logged: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            changes: tokio::sync::broadcast::channel(256).0,
            data_root,
        }
    }

    /// Parent identity for a child lifecycle envelope, without loading transcripts.
    pub async fn hook_parent_session_id(
        &self,
        session: String,
    ) -> Result<Option<String>, BtccError> {
        Ok(self
            .repository
            .by_child(session)
            .await
            .map_err(BtccError::from)?
            .map(|relation| relation.parent_session_id))
    }

    /// Change notifications after durable child execution state transitions.
    pub fn subscribe_changes(&self) -> tokio::sync::broadcast::Receiver<(String, String)> {
        self.changes.subscribe()
    }

    /// Signals an execution transition; readers reload the canonical projection.
    pub async fn notify_execution_changed(&self, session: &str) -> Result<(), BtccError> {
        if let Some(relation) = self
            .repository
            .by_child(session.into())
            .await
            .map_err(BtccError::from)?
        {
            let _ = self.changes.send((
                relation
                    .packet
                    .parent_chat_id
                    .unwrap_or(relation.parent_session_id),
                session.into(),
            ));
        }
        Ok(())
    }

    /// Delegates a reviewed Steward-mode plan to a steward subsession. The
    /// delegation is idempotent: a repeated request replays the stored one.
    pub async fn delegate_steward(
        &self,
        request: StewardDelegationRequest,
        reviewed: &WorkView,
    ) -> Result<Value, BtccError> {
        let request = self.inherit_steward_access(request).await?;
        let parent = self
            .parent_binding(
                &request.parent_session_id,
                SessionRole::Butler,
                BtccCode::ParentButlerSessionRequired,
            )
            .await?;
        let (plan, review) = accepted_plan(
            reviewed,
            ExecutionMode::Steward,
            BtccCode::StewardDelegationPlanModeRequired,
        )?;
        let accepted = (plan, Some(review));
        let parent_chat_id = parent
            .transport_bindings
            .iter()
            .find(|binding| binding.transport == "app" && !binding.peer_id.trim().is_empty())
            .map(|binding| binding.peer_id.clone())
            .ok_or_else(|| error(BtccCode::ParentAppBindingRequired))?;
        let identity = packets::steward_identity(&request, reviewed, accepted);
        let delegation_id = delegation::delegation_id(&delegation::STEWARD, &identity)?;
        if let Some(existing) = self.replay_existing(&delegation_id).await? {
            let result = self
                .repository
                .result_for_relation(existing.relation_id.clone())
                .await?;
            if result.is_none() {
                return Ok(helpers::existing_delegation_output(&existing));
            }
            return self
                .closed_feedback(&existing, &request.parent_turn_id)
                .await;
        }
        let ids = delegation::DelegationIds::derive(&delegation::STEWARD, delegation_id);
        let now = (self.now)();
        let mut packet = packets::steward(&ids, &request, parent_chat_id, reviewed, accepted);
        let withhold_prior;
        (packet.prior_context, withhold_prior) = self.followup_context(&request).await?;
        let envelope = child_envelope(ChildEnvelopeInput {
            role: "steward",
            delegation: &ids.delegation_id,
            child: &ids.child_session_id,
            parent_id: &request.parent_session_id,
            turn: &ids.child_turn_id,
            parent: &parent,
            model: &request.model_ref,
            reasoning: &request.reasoning_effort,
            text: render_steward_input(&packet, withhold_prior),
            attachments: packet.attachments.clone(),
            now: &now,
            schedule_run: packet.schedule_run.clone(),
        });
        let intent = DispatchIntent {
            envelope,
            metadata: DispatchMetadata {
                source: "btcc-subsession-delegation".into(),
            },
        };
        let mut create = ids.create(
            delegation::Parent {
                session_id: request.parent_session_id,
                turn_id: request.parent_turn_id,
                anchor_message_id: request.anchor_message_id,
            },
            helpers::delegation_title(request.safe_title.as_deref(), &request.request),
            packet,
            intent,
            now,
        );
        create.previous_relation_id = request.previous_relation_id;
        let stored = Box::pin(self.create_and_dispatch(create)).await?;
        Ok(delegation_output(&stored))
    }

    /// The parent session's binding, which must have `role`.
    async fn parent_binding(
        &self,
        session_id: &str,
        role: SessionRole,
        code: BtccCode,
    ) -> Result<crate::workspace::StoredSessionBinding, BtccError> {
        let parent = self
            .bindings
            .get_by_session_id(session_id)
            .await
            .map_err(BtccError::from)?
            .ok_or_else(|| error(code))?;
        if parent.role != role {
            return Err(error(code));
        }
        Ok(parent)
    }

    /// Re-dispatches a delegation that already exists.
    async fn replay_existing(
        &self,
        delegation_id: &str,
    ) -> Result<Option<crate::btcc::StoredSubsessionDelegation>, BtccError> {
        let Some(existing) = self
            .repository
            .by_delegation(delegation_id.to_owned())
            .await
            .map_err(BtccError::from)?
        else {
            return Ok(None);
        };
        self.prepare_child_binding(&existing).await?;
        self.replay(&existing).await?;
        if existing.packet.child_role == ChildRole::Worker {
            return self
                .repository
                .by_delegation(delegation_id.to_owned())
                .await
                .map_err(BtccError::from);
        }
        Ok(Some(existing))
    }

    /// Persists a new delegation, binds its child session and dispatches it.
    async fn create_and_dispatch(
        &self,
        create: SubsessionCreate,
    ) -> Result<crate::btcc::StoredSubsessionDelegation, BtccError> {
        let delegation_id = create.delegation_id.clone();
        self.repository
            .create(create)
            .await
            .map_err(BtccError::from)?;
        let stored = self
            .repository
            .by_delegation(delegation_id)
            .await
            .map_err(BtccError::from)?
            .ok_or_else(|| error(BtccCode::SubsessionPersistFailed))?;
        self.prepare_child_binding(&stored).await?;
        self.replay(&stored).await?;
        if stored.packet.child_role == ChildRole::Worker {
            self.notify_execution_changed(&stored.child_session_id)
                .await?;
            return self
                .repository
                .by_delegation(stored.delegation_id)
                .await
                .map_err(BtccError::from)?
                .ok_or_else(|| error(BtccCode::SubsessionPersistFailed));
        }
        Ok(stored)
    }

    async fn create_child_binding(
        &self,
        stored: &crate::btcc::StoredSubsessionDelegation,
        parent: &crate::workspace::StoredSessionBinding,
        role: SessionRole,
        // Passthrough: free-form session-binding metadata shared with the App runtime policy.
        metadata: Map<String, Value>,
    ) -> Result<(), BtccError> {
        // A child of a session in the data folder works in its own folder.
        let mut workspace_path = parent.workspace_path.clone();
        if crate::workspace::is_data_folder(workspace_path.as_ref(), &self.data_root).await {
            let folder = crate::workspace::chat_folder(&self.data_root, &stored.child_session_id);
            tokio::fs::create_dir_all(&folder).await.map_err(|source| {
                BtccError::relayed("subsession_child_folder_unavailable", source.to_string())
            })?;
            workspace_path = folder.to_string_lossy().into_owned();
        }
        self.bindings
            .upsert(UpsertSessionBinding {
                session_id: stored.child_session_id.clone(),
                role,
                project_id: parent.project_id.clone(),
                app_project_id: parent
                    .app_project_id
                    .clone()
                    .map_or(OwnOptional::Null, OwnOptional::Value),
                ledger_project_id: parent
                    .ledger_project_id
                    .clone()
                    .map_or(OwnOptional::Null, OwnOptional::Value),
                provider_thread_ref: Box::pin(self.continued_session(stored, &workspace_path))
                    .await?,
                workspace_path,
                runtime_adapter_id: "btcc-turn-runtime".into(),
                model_provider_id: stored
                    .packet
                    .model_ref
                    .split('/')
                    .next()
                    .unwrap_or("")
                    .into(),
                model_ref: stored.packet.model_ref.clone(),
                runtime_session_ref: None,
                transport_bindings: Vec::new(),
                lifecycle_state: None,
                created_at: None,
                updated_at: None,
                last_active_at: None,
                metadata: Some(metadata),
            })
            .await
            .map_err(BtccError::from)?;
        Ok(())
    }
    async fn ensure_child_binding(
        &self,
        stored: &crate::btcc::StoredSubsessionDelegation,
    ) -> Result<(), BtccError> {
        let role_name = stored.packet.child_role;
        let role = match role_name {
            ChildRole::Steward => SessionRole::Steward,
            ChildRole::Worker => SessionRole::Worker,
        };
        if let Some(existing) = self
            .bindings
            .get_by_session_id(&stored.child_session_id)
            .await
            .map_err(BtccError::from)?
        {
            if existing.role != role {
                return Err(error(BtccCode::SubsessionChildBindingMismatch));
            }
            return Ok(());
        }
        let parent = self
            .bindings
            .get_by_session_id(&stored.parent_session_id)
            .await
            .map_err(BtccError::from)?
            .ok_or_else(|| error(BtccCode::SubsessionParentBindingMissing))?;
        let access = stored.packet.access_mode.as_str();
        let metadata = child_metadata(role_name, &stored.packet, access, &parent);
        self.create_child_binding(stored, &parent, role, metadata)
            .await
    }
    async fn replay(
        &self,
        stored: &crate::btcc::StoredSubsessionDelegation,
    ) -> Result<(), BtccError> {
        if stored.packet.child_role == ChildRole::Worker {
            return Box::pin(self.admit_waiting(&stored.parent_session_id)).await;
        }
        let intent = stored
            .dispatch_intent
            .as_ref()
            .ok_or_else(|| error(BtccCode::SubsessionDispatchIntentInvalid))?;
        let envelope = serde_json::to_value(&intent.envelope).map_err(|source| {
            error(BtccCode::SubsessionDispatchIntentInvalid).with_source(source)
        })?;
        self.queue.enqueue(SubsessionEnqueue {
            envelope,
            metadata: Map::new(),
        })?;
        self.repository
            .mark_enqueued(stored.relation_id.clone())
            .await
            .map_err(BtccError::from)
    }
}
