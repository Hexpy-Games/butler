//! One tracked semantic projection quantum on the registered Conversation graph.

mod claim;
mod notice;
mod pending;
mod recovery;
mod stages;
use crate::cognition::graph::{ProviderCall, RepairBudget};
pub(crate) use notice::ProjectionSourceNotice;
use notice::assert_notice_current;
use parking_lot::Mutex;

use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::{Clock, CognitionRegistrationService, closed};
use crate::cognition::{
    CognitionCode, CognitionError, CognitionPathEnvironment, CognitionResult, GraphProgress,
    MemoryGenerationHandle, MemoryGenerationTarget, assert_mutation_authority, resolve_generation,
};
use crate::cognition::{extraction::CognitionVectorSearch, graph::GraphRepository};
use crate::coordination::{
    CognitionCoordinationHost, CognitionWaitClass, CognitionWriteAcquire,
    CognitionWriteCoordinator, CognitionWriteLease,
};
use butler_models::models::ProviderPromptPort;
use butler_turn::conversation::ConversationSourceReader;

type ProjectionWindowOwnerKey = (String, String, String);
type ActiveProjectionWindowOwners = Arc<Mutex<HashSet<ProjectionWindowOwnerKey>>>;

pub(super) struct ProjectionDependencies {
    pub provider: Arc<dyn ProviderPromptPort>,
    pub candidates: Arc<dyn CognitionVectorSearch>,
    pub host: Arc<dyn CognitionCoordinationHost>,
}

#[derive(Clone)]
pub(crate) struct ProjectSemanticWindowInput {
    pub data_root: PathBuf,
    pub target: MemoryGenerationTarget,
    pub job_id: String,
    pub notice: ProjectionSourceNotice,
    pub cancellation: Option<CancellationToken>,
    pub deadline_at_epoch_ms: Option<f64>,
    pub wait_class: CognitionWaitClass,
}

struct State {
    input: ProjectSemanticWindowInput,
    handle: MemoryGenerationHandle,
    canonical: ConversationSourceReader,
    graph: GraphRepository,
}

#[derive(Clone)]
struct Operation {
    state: Arc<Mutex<Option<State>>>,
    environment: CognitionPathEnvironment,
    coordinator: Arc<CognitionWriteCoordinator>,
    clock: Clock,
    shutdown: CancellationToken,
    cancellation: Option<CancellationToken>,
    deadline_at_epoch_ms: Option<f64>,
    wait_class: CognitionWaitClass,
    lock_path: PathBuf,
}

struct ActiveWindow {
    owners: ActiveProjectionWindowOwners,
    key: (String, String, String),
}
impl Drop for ActiveWindow {
    fn drop(&mut self) {
        self.owners.lock().remove(&self.key);
    }
}

impl CognitionRegistrationService {
    pub(crate) async fn project_semantic_window(
        &self,
        input: ProjectSemanticWindowInput,
    ) -> CognitionResult<Option<GraphProgress>> {
        let deps = self
            .projection
            .as_ref()
            .ok_or_else(|| {
                CognitionError::new(
                    CognitionCode::CognitionProjectionUnconfigured,
                    "cognition_projection_unconfigured",
                )
            })?
            .clone();
        let permit = self
            .admission
            .clone()
            .acquire_owned()
            .await
            .map_err(|source| closed().with_source(source))?;
        let token = {
            let lifecycle = self.lifecycle.lock();
            if lifecycle.closing {
                return Err(closed());
            }
            self.operations.token()
        };
        let environment = self.environment.clone();
        let coordinator = self.coordinator.clone();
        let clock = self.clock.clone();
        let shutdown = self.shutdown.clone();
        let owners = self.active_windows.clone();
        let (sender, receiver) = oneshot::channel();
        // Detached on purpose: the operation token/guard moved into the task keeps the
        // owner's close waiting for it, and the result returns through the oneshot,
        // so a cancelled caller cannot abandon the operation midway.
        tokio::spawn(async move {
            let _token = token;
            let _permit = permit;
            let result = run(
                environment,
                coordinator,
                clock,
                shutdown,
                owners,
                deps,
                input,
            )
            .await;
            let _ = sender.send(result);
        });
        receiver.await.map_err(|source| {
            CognitionError::new(
                CognitionCode::MemoryProjectionOperationFailed,
                "memory_projection_operation_failed",
            )
            .with_source(source)
        })?
    }
}

async fn run(
    environment: CognitionPathEnvironment,
    coordinator: Arc<CognitionWriteCoordinator>,
    clock: Clock,
    shutdown: CancellationToken,
    owners: ActiveProjectionWindowOwners,
    deps: Arc<ProjectionDependencies>,
    input: ProjectSemanticWindowInput,
) -> CognitionResult<Option<GraphProgress>> {
    let prepared_environment = environment.clone();
    let prepared = tokio::task::spawn_blocking(move || prepare(input, &prepared_environment))
        .await
        .map_err(join_error)??;
    let operation = Operation {
        lock_path: environment.consolidation_lock(&prepared.input.data_root),
        cancellation: prepared.input.cancellation.clone(),
        deadline_at_epoch_ms: prepared.input.deadline_at_epoch_ms,
        wait_class: prepared.input.wait_class,
        state: Arc::new(Mutex::new(Some(prepared))),
        environment,
        coordinator,
        clock,
        shutdown,
    };
    let result = execute(&operation, &owners, &deps).await;
    let close = operation.close().await;
    close.and(result)
}

fn prepare(
    input: ProjectSemanticWindowInput,
    environment: &CognitionPathEnvironment,
) -> CognitionResult<State> {
    let handle = resolve_generation(&input.data_root, environment, &input.target)?;
    let canonical_path = handle
        .canonical_snapshot_path
        .clone()
        .unwrap_or_else(|| handle.source_root.join("runtime/conversation-store.sqlite"));
    let canonical =
        ConversationSourceReader::open(&canonical_path).map_err(CognitionError::from)?;
    let graph = GraphRepository::open(&handle.graph_path)?;
    Ok(State {
        input,
        handle,
        canonical,
        graph,
    })
}

async fn execute(
    operation: &Operation,
    owners: &ActiveProjectionWindowOwners,
    deps: &ProjectionDependencies,
) -> CognitionResult<Option<GraphProgress>> {
    let claim = match claim::next(operation, owners, deps).await? {
        claim::Next::Window(claim) => claim,
        claim::Next::Settled(progress) => return Ok(Some(*progress)),
        claim::Next::Empty => return Ok(None),
    };
    let key = (
        claim.job_id.clone(),
        claim.window_ref.clone(),
        claim.owner_nonce.clone(),
    );
    let _active = ActiveWindow {
        owners: owners.clone(),
        key,
    };
    let adapter_entered = Arc::new(AtomicBool::new(false));
    let result = execute_claimed(operation, &claim, deps, adapter_entered.clone()).await;
    match result {
        Ok(progress) => Ok(Some(progress)),
        Err(error) => settle_failure(operation, &claim, deps, &error, &adapter_entered)
            .await
            .map(Some),
    }
}

/// Records why the claimed window failed: a context expansion or an
/// unsupported disposition when the extractor said so, else a failure.
async fn settle_failure(
    operation: &Operation,
    claim: &crate::cognition::graph::ClaimedProjectionWindow,
    deps: &ProjectionDependencies,
    error: &CognitionError,
    adapter_entered: &AtomicBool,
) -> CognitionResult<GraphProgress> {
    if cancelled(operation, error) {
        return Err(error.clone());
    }
    let provider = if adapter_entered.load(Ordering::Acquire) {
        ProviderCall::Made
    } else {
        ProviderCall::NotMade
    };
    let settlement = operation.settlement(deps.host.now_epoch_millis().saturating_add(5_000));
    let job = claim.job_id.clone();
    let window = claim.window_ref.clone();
    let nonce = claim.owner_nonce.clone();
    let code = error.code();
    let (repair, resume_at) = failure_retry(error);
    let clock = operation.clock.clone();
    settlement
        .write(move |state| {
            let code = match assert_current(state, &clock()) {
                Ok(()) => code,
                Err(error)
                    if crate::cognition::graph::source_validity::is_invalid(error.code())
                        || error.code() == "memory_write_busy" =>
                {
                    error.code()
                }
                Err(error) => return Err(error),
            };
            let owner = crate::cognition::graph::ProjectionWindowOwner {
                job_id: &job,
                window_ref: &window,
                nonce: &nonce,
            };
            if matches!(
                code,
                "memory_extract_needs_context" | "memory_extract_unsupported"
            ) {
                let needs_context = code == "memory_extract_needs_context";
                let pinned = state.graph.pinned_extract_input(&window, &nonce)?;
                let revised = (needs_context && pinned.context_expansion.unwrap_or(0.0) < 1.0)
                    .then(|| {
                        state
                            .graph
                            .expand_context(&state.canonical, &state.handle.source_root, &pinned)
                            .ok()
                    })
                    .flatten();
                state.graph.record_window_disposition(
                    owner,
                    if needs_context {
                        "needs_context"
                    } else {
                        "unsupported"
                    },
                    revised.as_ref(),
                    &clock(),
                    provider,
                )?;
            } else {
                state.graph.settle_window_failure(
                    owner,
                    code,
                    &clock(),
                    provider,
                    repair,
                    resume_at.as_deref(),
                )?;
            }
            state.graph.progress(&job)
        })
        .await
}

/// The extractor's cancellation, or a write refused because the caller
/// cancelled: neither is the window's failure.
fn cancelled(operation: &Operation, error: &CognitionError) -> bool {
    error.code() == CognitionCode::MemoryExtractCancelled.as_str()
        || (error.code() == CognitionCode::MemoryWriteAborted.as_str()
            && operation
                .cancellation
                .as_ref()
                .is_some_and(CancellationToken::is_cancelled))
}

fn failure_retry(error: &CognitionError) -> (RepairBudget, Option<String>) {
    let message = error.message();
    let repair = if message.starts_with("repair_exhausted:") {
        RepairBudget::Exhausted
    } else {
        RepairBudget::Remaining
    };
    let resume_at = (error.code() == "memory_extract_provider_paused" && !message.is_empty())
        .then_some(message);
    (repair, resume_at)
}

async fn execute_claimed(
    operation: &Operation,
    claim: &Arc<crate::cognition::graph::ClaimedProjectionWindow>,
    deps: &ProjectionDependencies,
    adapter_entered: Arc<AtomicBool>,
) -> CognitionResult<GraphProgress> {
    let prepared_claim = claim.clone();
    let current_clock = operation.clock.clone();
    let pinned = operation
        .read(move |state| {
            let input = if let Some(saved) = &prepared_claim.pinned_input {
                serde_json::from_str(saved).map_err(json_error)?
            } else {
                state.graph.build_extract_input(
                    &state.canonical,
                    &state.handle.source_root,
                    &prepared_claim.job_id,
                    &prepared_claim.window_ref,
                    &prepared_claim.source_refs,
                )?
            };
            assert_notice_current(state, &input.revision, &current_clock())?;
            Ok(input)
        })
        .await?;
    let pin_input = pinned.clone();
    let pin_claim = claim.clone();
    let pin_clock = operation.clock.clone();
    operation
        .write(move |state| {
            assert_current(state, &pin_clock())?;
            state.graph.pin_projection_input(
                &pin_claim.window_ref,
                &pin_claim.owner_nonce,
                &pin_input,
                None,
            )
        })
        .await?;
    // Stage execution and same-operation final apply are owned by `stages`.
    stages::execute(
        operation.clone(),
        claim.clone(),
        pinned,
        deps,
        adapter_entered,
    )
    .await
}

impl Operation {
    fn settlement(&self, deadline_at_epoch_ms: i64) -> Self {
        let mut settled = self.clone();
        settled.cancellation = None;
        settled.shutdown = CancellationToken::new();
        settled.deadline_at_epoch_ms = Some(deadline_at_epoch_ms as f64);
        settled
    }
    async fn acquire(&self) -> CognitionResult<CognitionWriteLease> {
        if self.shutdown.is_cancelled()
            || self
                .cancellation
                .as_ref()
                .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(CognitionError::new(
                CognitionCode::MemoryWriteAborted,
                "memory_write_aborted",
            ));
        }
        let request = CognitionWriteAcquire {
            lock_path: self.lock_path.clone(),
            purpose: Some("projection".into()),
            deadline_at_epoch_ms: self.deadline_at_epoch_ms,
            cancellation: Some(
                self.cancellation
                    .clone()
                    .unwrap_or_else(|| self.shutdown.clone()),
            ),
        };
        let acquire = self.coordinator.acquire(request, self.wait_class);
        let lease = if let Some(cancel) = &self.cancellation {
            tokio::select! {biased;() = self.shutdown.cancelled()=>return Err(write_aborted()),() = cancel.cancelled()=>return Err(write_aborted()),result=acquire=>result.map_err(CognitionError::from)?}
        } else {
            tokio::select! {biased;() = self.shutdown.cancelled()=>return Err(write_aborted()),result=acquire=>result.map_err(CognitionError::from)?}
        };
        lease
            .ok_or_else(|| CognitionError::new(CognitionCode::MemoryWriteBusy, "memory_write_busy"))
    }
    async fn write<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut State) -> CognitionResult<T> + Send + 'static,
    ) -> CognitionResult<T> {
        let lease = self.acquire().await?;
        let shared = self.state.clone();
        let lock_path = self.lock_path.clone();
        let environment = self.environment.clone();
        tokio::task::spawn_blocking(move || {
            let mut guard = shared.lock();
            let state = guard.as_mut().ok_or_else(closed)?;
            lease
                .assert_for_path(&lock_path)
                .map_err(CognitionError::from)?;
            let result = assert_mutation_authority(
                &state.input.data_root,
                &environment,
                &state.input.target,
                &state.handle,
            )
            .and_then(|()| operation(state));
            let release = lease.release(result.is_ok()).map_err(CognitionError::from);
            release.and(result)
        })
        .await
        .map_err(join_error)?
    }
    async fn read<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut State) -> CognitionResult<T> + Send + 'static,
    ) -> CognitionResult<T> {
        let shared = self.state.clone();
        tokio::task::spawn_blocking(move || {
            let mut guard = shared.lock();
            operation(guard.as_mut().ok_or_else(closed)?)
        })
        .await
        .map_err(join_error)?
    }
    async fn close(&self) -> CognitionResult<()> {
        let shared = self.state.clone();
        tokio::task::spawn_blocking(move || {
            let state = shared.lock().take().ok_or_else(closed)?;
            let graph = state.graph.close();
            let canonical = state.canonical.close().map_err(CognitionError::from);
            canonical.and(graph)
        })
        .await
        .map_err(join_error)?
    }
}

fn assert_current(state: &State, now: &str) -> CognitionResult<()> {
    let revision = state.graph.job_revision(&state.input.job_id)?;
    assert_notice_current(state, &revision, now)
}

fn write_aborted() -> CognitionError {
    CognitionError::new(CognitionCode::MemoryWriteAborted, "memory_write_aborted")
}
fn join_error(error: tokio::task::JoinError) -> CognitionError {
    CognitionError::new(
        CognitionCode::MemoryProjectionOperationFailed,
        error.to_string(),
    )
    .with_source(error)
}
fn json_error(error: impl std::error::Error + Send + Sync + 'static) -> CognitionError {
    CognitionError::new(CognitionCode::MemoryExtractInvalidJson, error.to_string())
        .with_source(error)
}
