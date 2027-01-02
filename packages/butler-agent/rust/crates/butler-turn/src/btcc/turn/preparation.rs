//! Native BTCC Turn preparation in the source orchestration order.

mod chat_fallback;
mod context;
mod inherited_access;
mod model;
mod origin;
mod refresh;
mod request;
mod subsession;

use std::sync::Arc;

use serde_json::{Map, Value};

use super::{
    ConversationProjection, PortFuture, PreparedExecution, PreparedTurn, SettledTurn,
    TurnPreparation, TurnStore,
};
use crate::btcc::BtccCode;
use crate::btcc::storage::{BtccRepositories, StorageCode, WakeAuthorization};
use crate::btcc::{BtccError, ReasoningEffort, TurnRequest, TurnTrigger};
use crate::conversation::{
    AgentConversationStore, CompletionObservation, ConversationAdmissionObserver,
    ConversationAdmissionTurn, ConversationAdmissionTurnInput,
};
use crate::workspace::{SessionBindingStore, StoredSessionBinding};

/// Assembles the context a turn is admitted with.
pub trait AdmissionContextPort: Send + Sync {
    /// The butler context of a request; without `memory`, no section learned
    /// from the user.
    fn build_butler<'a>(
        &'a self,
        request: &'a TurnRequest,
        binding: &'a StoredSessionBinding,
        memory: bool,
    ) -> PortFuture<'a, ContextAssembly>;
    /// The steward context of a subsession request.
    fn build_steward<'a>(
        &'a self,
        request: &'a TurnRequest,
        binding: &'a StoredSessionBinding,
    ) -> PortFuture<'a, ContextAssembly>;
    /// Adds the recent conversation to a butler context.
    fn include_recent<'a>(
        &'a self,
        request: &'a TurnRequest,
        binding: &'a StoredSessionBinding,
        assembly: ContextAssembly,
    ) -> PortFuture<'a, ContextAssembly>;
}

/// The model catalog admission selects from.
pub trait AdmissionModelCatalogPort: Send + Sync {
    /// Metadata of the requested models.
    fn snapshot(
        &self,
        requested_model_refs: Vec<String>,
    ) -> PortFuture<'_, AdmissionModelCatalogSnapshot>;
}

/// One section of an assembled context.
#[derive(Clone, Debug, PartialEq)]
pub struct ContextSection {
    pub id: String,
    pub title: String,
    pub content: String,
    pub region: Option<String>,
    pub projection_class: String,
    pub scope_kind: String,
    // Passthrough: records owned by the context assembler, relayed.
    pub source: Option<Value>,
}

/// An assembled context by region.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ContextAssembly {
    pub static_context: Vec<ContextSection>,
    pub live_configuration: Vec<ContextSection>,
    pub runtime_state: Vec<ContextSection>,
    pub working_context: Vec<ContextSection>,
    pub retrieved_context: Vec<ContextSection>,
    pub current_input: Vec<ContextSection>,
    // Passthrough: records owned by the context assembler, relayed.
    pub references: Vec<Value>,
    pub live_config_hash: String,
}

/// Catalog metadata of a requested model.
#[derive(Clone, Debug, PartialEq)]
pub struct AdmissionModelMetadata {
    pub requested_model_ref: String,
    pub provider_id: String,
    pub provider_family_id: Option<String>,
    pub model_id: String,
    pub reasoning_efforts: Vec<ReasoningEffort>,
    pub default_reasoning_effort: ReasoningEffort,
    pub context_window_tokens: Option<f64>,
    /// Cached-input price over uncached-input price from the catalog's
    /// published list price; `None` when the model has no published price.
    pub cached_input_price_ratio: Option<f64>,
}

/// The catalog metadata admission decides on.
#[derive(Clone, Debug, PartialEq)]
pub struct AdmissionModelCatalogSnapshot {
    pub metadata: Vec<AdmissionModelMetadata>,
    pub retry_ceiling: Option<f64>,
}

type ParentAccessResolver = Arc<
    dyn Fn(
            StoredSessionBinding,
            Option<crate::btcc::ScheduleRunContext>,
        ) -> PortFuture<'static, crate::btcc::AccessMode>
        + Send
        + Sync,
>;
type ChatFallbackResolver =
    Arc<dyn Fn() -> PortFuture<'static, crate::btcc::ModelFallback> + Send + Sync>;

/// Prepares turns: replays stored admissions or admits new ones with context and model.
pub struct DefaultTurnPreparation {
    binding_store: SessionBindingStore,
    conversation_store: AgentConversationStore,
    repositories: BtccRepositories,
    observer: Arc<dyn ConversationAdmissionObserver>,
    context: Arc<dyn AdmissionContextPort>,
    models: Arc<dyn AdmissionModelCatalogPort>,
    parent_access: Option<ParentAccessResolver>,
    chat_fallback: Option<ChatFallbackResolver>,
}

impl DefaultTurnPreparation {
    /// A preparation over the binding, conversation and turn stores and the context and catalog ports.
    pub fn new(
        binding_store: SessionBindingStore,
        conversation_store: AgentConversationStore,
        repositories: BtccRepositories,
        observer: Arc<dyn ConversationAdmissionObserver>,
        context: Arc<dyn AdmissionContextPort>,
        models: Arc<dyn AdmissionModelCatalogPort>,
    ) -> Self {
        Self {
            binding_store,
            conversation_store,
            repositories,
            observer,
            context,
            models,
            parent_access: None,
            chat_fallback: None,
        }
    }

    /// Resolve App parent controls on demand when admitting a new child turn.
    pub fn with_parent_access(mut self, resolver: ParentAccessResolver) -> Self {
        self.parent_access = Some(resolver);
        self
    }

    /// Resolve the chat's current backup models when admitting a new child turn.
    pub fn with_chat_fallback(mut self, resolver: ChatFallbackResolver) -> Self {
        self.chat_fallback = Some(resolver);
        self
    }

    /// Prepares a turn: a known turn replays its stored admission; a new one
    /// is authorized, its context assembled and snapshotted and its model
    /// admitted.
    async fn prepare_owned(&self, request: TurnRequest) -> Result<PreparedExecution, BtccError> {
        let stored = match self.repositories.find_turn(&request.turn_id).await {
            Ok(turn) => turn,
            // A failed lookup of a resume must not read as "not admitted".
            Err(error) if request.resume => return Err(error),
            Err(_) => None,
        };
        if let Some(turn) = stored {
            request::assert_replay_identity(&turn, &request)?;
            let binding = request::replay_binding(&turn, &request)?;
            let command = self.inherited_resume_command(&request).await?;
            self.refresh_copies(&turn, &request).await?;
            return self
                .finish(request, binding, command, Admission::Replay)
                .await;
        }
        if request.resume {
            return Err(BtccError::relayed(
                StorageCode::TurnNotAdmitted.as_str(),
                format!("BTCC Turn is not admitted: {}", request.turn_id),
            ));
        }
        self.authorize_wake(&request).await?;
        let binding = self.stored_binding(&request.session_id).await?;
        let binding = self.inherited_binding(binding).await?;
        request::assert_binding_role(&binding, &request)?;
        let subsession = subsession::read(&binding)?;
        let assembly = self
            .assemble_context(&request, &binding, subsession.as_ref())
            .await?;
        let controls = request
            .execution_controls
            .as_ref()
            .map(super::super::execution_controls::ExecutionControls::verify)
            .transpose()?;
        let context = context::snapshot(
            &self.repositories,
            &binding,
            &request,
            &assembly,
            subsession.as_ref(),
            controls.as_ref(),
        )
        .await?;
        let binding = self.followed_fallback(binding, subsession.is_some()).await;
        let refs = model::requested_refs(&binding, controls.as_ref())?;
        let catalog = self.models.snapshot(model::catalog_refs(&refs)).await?;
        let selection = model::admit(&binding, controls.as_ref(), &catalog)?;
        let command = request::fresh_command(&request, selection, context)?;
        self.finish(request, binding, command, Admission::Fresh)
            .await
    }

    /// An authorized wake must be granted by its source turn's authorization.
    async fn authorize_wake(&self, request: &TurnRequest) -> Result<(), BtccError> {
        let TurnTrigger::AuthorizedWake {
            source_turn_id,
            authorization_ref,
            result_scope_ref,
            ..
        } = &request.trigger
        else {
            return Ok(());
        };
        let authorized = self
            .repositories
            .validate_wake(WakeAuthorization {
                source_turn_id: source_turn_id.clone(),
                authorization_ref: authorization_ref.clone(),
                result_scope_ref: result_scope_ref.clone(),
            })
            .await?;
        if !authorized {
            return Err(error(
                BtccCode::WakeAuthorizationDenied,
                "BTCC authorized wake denied",
            ));
        }
        Ok(())
    }

    async fn stored_binding(&self, session_id: &str) -> Result<StoredSessionBinding, BtccError> {
        self.binding_store
            .get_by_session_id(session_id)
            .await
            .map_err(BtccError::from)?
            .ok_or_else(|| {
                error(
                    BtccCode::SessionBindingMissing,
                    format!("Missing stored BTCC session binding: {session_id}"),
                )
            })
    }

    /// The steward context of a subsession, or the butler context with its
    /// recent conversation; both must carry the EOL profile section.
    async fn assemble_context(
        &self,
        request: &TurnRequest,
        binding: &StoredSessionBinding,
        subsession: Option<&crate::btcc::subsessions::SubsessionMetadata>,
    ) -> Result<ContextAssembly, BtccError> {
        let memory = crate::btcc::turn_options(request).is_none_or(|options| options.memory);
        let assembly = self
            .build_assembly(request, binding, subsession, memory)
            .await?;
        if subsession.is_some() || !memory {
            return Ok(assembly);
        }
        self.context
            .include_recent(request, binding, assembly)
            .await
    }

    async fn build_assembly(
        &self,
        request: &TurnRequest,
        binding: &StoredSessionBinding,
        subsession: Option<&crate::btcc::subsessions::SubsessionMetadata>,
        memory: bool,
    ) -> Result<ContextAssembly, BtccError> {
        if subsession.is_some() {
            let assembly = self.context.build_steward(request, binding).await?;
            subsession::validate_assembly(&assembly, BtccCode::SubsessionContextAssemblyInvalid)?;
            return Ok(assembly);
        }
        let assembly = self.context.build_butler(request, binding, memory).await?;
        subsession::validate_assembly(&assembly, BtccCode::ButlerEolContextAssemblyInvalid)?;
        Ok(assembly)
    }

    async fn finish(
        &self,
        request: TurnRequest,
        binding: StoredSessionBinding,
        command: crate::btcc::TurnCommand,
        admission_kind: Admission,
    ) -> Result<PreparedExecution, BtccError> {
        let origin = origin::resolve(
            self.conversation_store.collation().as_ref(),
            &binding,
            &request,
        )?;
        let admission = ConversationAdmissionTurn::begin(ConversationAdmissionTurnInput {
            store: self.conversation_store.clone(),
            binding: request::conversation_binding(&binding),
            envelope: request::conversation_envelope(&request),
            turn_id: request.turn_id.clone(),
            timestamp: request.message.timestamp.clone(),
            origin,
            observer: Arc::clone(&self.observer),
        })
        .await
        .map_err(BtccError::from)?;
        admission.admit_inbound().await.map_err(BtccError::from)?;
        // A turn that goes on may do so after a card the user answered.
        if admission_kind == Admission::Replay {
            let answers = self
                .repositories
                .turn_answers(request.turn_id.clone())
                .await?;
            admission
                .admit_card_answers(answers)
                .await
                .map_err(BtccError::from)?;
        }
        let admission_input_hash = request::admission_hash(&command)?;
        let turn = PreparedTurn {
            preparation_id: request.turn_id.clone(),
            request,
            command,
            admission_input_hash,
            is_fresh: admission_kind == Admission::Fresh,
        };
        let conversation = ConversationProjection::new(
            admission,
            self.conversation_store.clone(),
            turn.request.turn_id.clone(),
        );
        Ok(PreparedExecution {
            turn,
            conversation: Box::new(conversation),
        })
    }
}

impl TurnPreparation for DefaultTurnPreparation {
    fn prepare(&self, request: TurnRequest) -> PortFuture<'_, PreparedExecution> {
        Box::pin(self.prepare_owned(request))
    }

    fn close_settled(&self, session_id: &str, settled: &[SettledTurn]) -> PortFuture<'_, ()> {
        let session_id = session_id.to_owned();
        let settled = settled.to_vec();
        Box::pin(async move {
            let binding = self
                .binding_store
                .get_by_session_id(&session_id)
                .await
                .map_err(BtccError::from)?
                .ok_or_else(|| {
                    error(
                        BtccCode::SessionBindingMissing,
                        format!("Missing stored BTCC session binding: {session_id}"),
                    )
                })?;
            let now = self.conversation_store.identity_clock().now_iso();
            for s in settled {
                if let Some(read_only) = s.outside {
                    self.conversation_store
                        .mark_outside_turn(&s.turn_id, read_only)
                        .await?;
                }
                if let Some(answered) = self
                    .conversation_store
                    .finalize_answered(&s.turn_id, s.answer_turn_id.as_deref(), &now)
                    .await?
                {
                    let _ = self
                        .observer
                        .completion_observation(CompletionObservation {
                            project_id: binding.project_id.clone(),
                            runtime_session_id: session_id.clone(),
                            conversation_session_id: answered.session_id,
                            conversation_turn_id: s.turn_id,
                            inbound_message_id: answered.request_message_id,
                            outbound_message_id: answered.assistant_message_id.unwrap_or_default(),
                            outcome_generation: answered.generation,
                            completed_at: now.clone(),
                        })
                        .await;
                }
            }
            Ok(())
        })
    }
}

/// Whether a prepared turn is newly admitted or replays a stored admission.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Admission {
    Fresh,
    Replay,
}

fn error(code: BtccCode, message: impl Into<String>) -> BtccError {
    BtccError::detected(code, message)
}

// Passthrough: parse boundary validating untyped JSON into typed values.
fn object(value: Option<&Value>) -> &Map<String, Value> {
    match value.and_then(Value::as_object) {
        Some(value) => value,
        None => empty_object(),
    }
}
fn empty_object() -> &'static Map<String, Value> {
    static EMPTY: std::sync::OnceLock<Map<String, Value>> = std::sync::OnceLock::new();
    EMPTY.get_or_init(Map::new)
}

// Passthrough: parse boundary validating untyped JSON into typed values.
fn js_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_some_and(|value| value != 0.0),
        Value::String(value) => !value.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}
