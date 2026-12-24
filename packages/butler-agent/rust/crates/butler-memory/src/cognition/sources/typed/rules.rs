//! Explicit rule owner: inventory, lease-bound journal and request recovery.
#[cfg(feature = "e2e-fixtures")]
mod capture_fixture;
mod inventory;
mod journal;
mod lifetime;
mod pending;
mod purge;
pub use journal::fence_instruction_project;
mod transaction;
mod work;

use super::write::{ExplicitMemoryUpdateInput, explicit_rule_revision, sha256};
use super::{ExplicitRuleBinding, RuleOperation, read_binding};
use crate::cognition::{
    CognitionCode, CognitionError, CognitionPathEnvironment, CognitionResult, CompletionPublisher,
    MemoryGenerationTarget, active_memory_descriptor_exists, assert_mutation_authority,
    ensure_data_authority, resolve_active_generation,
};
use crate::coordination::{CognitionWaitClass, CognitionWriteAcquire, CognitionWriteCoordinator};
use inventory::Inventory;
pub use inventory::{RememberedRule, list_chat_instructions, list_remembered_rules};
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

/// Exact owner target supplied by a trusted adapter, never by model revisions.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct RememberedRuleTarget {
    /// Stable opaque rule handle.
    pub handle: String,
    /// Revision displayed by the selecting snapshot.
    pub expected_revision: String,
    /// Exact binding authorized by the adapter; None means All chats.
    pub project_id: Option<String>,
}

/// Durable mutation receipt. Recall projection of corrected text is asynchronous.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RememberedRuleReceipt {
    /// Stable handle.
    pub rule: String,
    /// Idempotency key.
    pub operation_id: String,
    /// active or forgotten.
    pub state: String,
    /// This request replayed a completed operation.
    pub replayed: bool,
    /// Current semantic projection readiness; omitted for forgotten rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recall_state: Option<String>,
}

/// Synchronous commit boundary observer, invoked only under the mutation lease.
pub type RuleCommitObserver = Arc<dyn Fn(&str, &str) -> CognitionResult<()> + Send + Sync>;

/// Process-owned rule mutation service using the shared consolidation lease.
#[derive(Clone)]
pub struct RememberedRuleOwner {
    data_root: PathBuf,
    environment: CognitionPathEnvironment,
    coordinator: Arc<CognitionWriteCoordinator>,
    publisher: Arc<CompletionPublisher>,
    commit_observer: Option<RuleCommitObserver>,
}

impl RememberedRuleOwner {
    /// Compose the owner with the existing coordinator and completion queue.
    pub fn new(
        data_root: PathBuf,
        environment: CognitionPathEnvironment,
        coordinator: Arc<CognitionWriteCoordinator>,
        publisher: Arc<CompletionPublisher>,
    ) -> Self {
        Self {
            data_root,
            environment,
            coordinator,
            publisher,
            commit_observer: None,
        }
    }

    /// Attach commit diagnostics or deterministic fault injection; no idle work.
    #[must_use]
    pub fn with_commit_observer(mut self, observer: RuleCommitObserver) -> Self {
        self.commit_observer = Some(observer);
        self
    }

    fn checkpoint(&self, stage: &str, operation: &str) -> CognitionResult<()> {
        self.commit_observer
            .as_ref()
            .map_or(Ok(()), |observe| observe(stage, operation))
    }

    /// List complete active rows for the authenticated settings adapter.
    pub async fn list(&self) -> CognitionResult<Vec<RememberedRule>> {
        let owner = self.clone();
        tokio::task::spawn_blocking(move || {
            owner.authority()?;
            list_remembered_rules(&owner.root(), None)
        })
        .await
        .map_err(failure_source)?
    }

    /// Remember a new rule. Targeted changes are enabled only after exclusion wiring.
    pub async fn remember(
        &self,
        input: ExplicitMemoryUpdateInput,
        cancellation: CancellationToken,
    ) -> CognitionResult<RememberedRuleReceipt> {
        self.wait_for_first_generation(cancellation.clone()).await?;
        if cancellation.is_cancelled() {
            return Err(failure("rule_write_cancelled"));
        }
        let receipt = self.capture(input, None, None).await?;
        Ok(self.finish_capture(receipt).await)
    }

    /// Remember from a chat, including a lasting repeat of its session-scoped instruction.
    pub async fn remember_in_chat(
        &self,
        input: ExplicitMemoryUpdateInput,
        session: String,
        cancellation: CancellationToken,
    ) -> CognitionResult<RememberedRuleReceipt> {
        self.wait_for_first_generation(cancellation.clone()).await?;
        if cancellation.is_cancelled() {
            return Err(failure("rule_write_cancelled"));
        }
        let receipt = self.capture(input, None, Some(session)).await?;
        Ok(self.finish_capture(receipt).await)
    }

    /// Correct a selected rule without changing its immutable binding.
    pub async fn correct(
        &self,
        target: RememberedRuleTarget,
        input: ExplicitMemoryUpdateInput,
        cancellation: CancellationToken,
    ) -> CognitionResult<RememberedRuleReceipt> {
        self.wait_for_first_generation(cancellation.clone()).await?;
        if input.project_id != target.project_id {
            return Err(failure("rule_binding_mismatch"));
        }
        if cancellation.is_cancelled() {
            return Err(failure("rule_write_cancelled"));
        }
        let receipt = self.capture(input, Some(target), None).await?;
        Ok(self.finish_capture(receipt).await)
    }

    async fn finish_capture(&self, receipt: RememberedRuleReceipt) -> RememberedRuleReceipt {
        let drained = self.drain_inline_captures().await;
        let receipt = journal::settled_receipt(self.root(), receipt).await;
        // Settle the receipt before waking the consumer for another attempt.
        if drained.is_err() && work::armed(&self.root()) {
            crate::cognition::signal_memory_work();
        }
        receipt
    }

    /// Delete the selected saved rule only. Chats and archived revisions are kept.
    pub async fn forget(
        &self,
        target: RememberedRuleTarget,
        operation_id: String,
        conversation_session_id: Option<String>,
        conversation_message_id: Option<String>,
        cancellation: CancellationToken,
    ) -> CognitionResult<RememberedRuleReceipt> {
        self.run(
            transaction::Request::Forget {
                target,
                operation_id,
                conversation_session_id,
                conversation_message_id,
            },
            cancellation,
        )
        .await
    }

    /// Recover targeted rule work, leaving unfinished changes armed for the memory
    /// consumer to retry with its backoff.
    pub async fn recover(&self) -> CognitionResult<()> {
        let owner = self.clone();
        let prepared = tokio::task::spawn_blocking(move || {
            work::arm_pending(&owner.root())?;
            owner.authority()?;
            journal::recover_capture_index(&owner.root())?;
            let _ = journal::overlay(&owner.root(), vec![])?;
            Ok::<_, CognitionError>(())
        })
        .await
        .map_err(failure_source)
        .flatten();
        match prepared {
            Ok(()) => self.drain_captures().await.map(|_| ()),
            Err(error) => {
                if work::armed(&self.root()) {
                    crate::cognition::signal_memory_work();
                }
                Err(error)
            }
        }
    }

    /// Fresh publication owns the writer gate before explicit writes are admitted.
    /// Existing generations keep capture independent of owner transactions.
    async fn wait_for_first_generation(
        &self,
        cancellation: CancellationToken,
    ) -> CognitionResult<()> {
        let owner = self.clone();
        let executor = tokio::runtime::Handle::current();
        tokio::task::spawn_blocking(move || {
            if active_memory_descriptor_exists(&owner.data_root, &owner.environment)? {
                return Ok(());
            }
            // Both the descriptor probe and the coordinator's SQLite attempts
            // run off Tokio workers, just like the mutation lease in run().
            let lease = executor
                .block_on(owner.coordinator.acquire(
                    CognitionWriteAcquire {
                        lock_path: owner.environment.consolidation_lock(&owner.data_root),
                        purpose: Some("remembered_rule".into()),
                        deadline_at_epoch_ms: None,
                        cancellation: Some(cancellation),
                    },
                    CognitionWaitClass::Interactive,
                ))
                .map_err(CognitionError::from)?;
            if let Some(lease) = lease {
                lease.release(false).map_err(CognitionError::from)?;
            }
            // A cancelled/bounded wait or absent publisher leaves authority()
            // responsible for reporting the actual generation state.
            Ok(())
        })
        .await
        .map_err(failure_source)?
    }

    pub(crate) fn retry_in(&self) -> Option<Duration> {
        work::retry_in(&self.root())
    }

    pub(crate) fn retry_now(&self) {
        work::due(&self.root());
    }

    async fn run(
        &self,
        request: transaction::Request,
        cancellation: CancellationToken,
    ) -> CognitionResult<RememberedRuleReceipt> {
        self.wait_for_first_generation(cancellation.clone()).await?;
        let owner = self.clone();
        tokio::task::spawn_blocking(move || owner.authority())
            .await
            .map_err(failure_source)??;
        let lock = self.environment.consolidation_lock(&self.data_root);
        let coordinator = self.coordinator.clone();
        let request_lock = lock.clone();
        let wait_cancellation = cancellation.clone();
        let executor = tokio::runtime::Handle::current();
        // The coordinator performs SQLite attempts synchronously.
        let lease = tokio::task::spawn_blocking(move || {
            executor.block_on(coordinator.acquire(
                CognitionWriteAcquire {
                    lock_path: request_lock,
                    purpose: Some("remembered_rule".into()),
                    deadline_at_epoch_ms: None,
                    cancellation: Some(wait_cancellation),
                },
                CognitionWaitClass::Interactive,
            ))
        })
        .await
        .map_err(failure_source)?
        .map_err(CognitionError::from)?
        .ok_or_else(|| failure("rule_write_busy"))?;
        let owner = self.clone();
        tokio::task::spawn_blocking(move || {
            lease.assert_for_path(&lock).map_err(CognitionError::from)?;
            owner.authority()?;
            let result = if cancellation.is_cancelled() {
                Err(failure("rule_write_cancelled"))
            } else {
                let target_handle = match &request {
                    transaction::Request::Forget { target, .. } => Some(target.handle.clone()),
                    transaction::Request::Remember { .. } => None,
                };
                journal::drain_locked(&owner)
                    .and_then(|_| transaction::run(&owner, Some(request)))
                    .map_err(|error| {
                        let message = match pending::read(&owner.root()) {
                            Ok(pending::Pending::Absent) => return error,
                            Ok(pending::Pending::Change(change))
                                if target_handle.as_deref()
                                    == Some(change.entry.handle.as_str())
                                    && change.entry.state != "active" =>
                            {
                                "Rule change is pending recovery."
                            }
                            Ok(_) | Err(_) => {
                                "The rule was not deleted. An earlier rule change has not finished."
                            }
                        };
                        CognitionError::new(CognitionCode::MemorySourceUnavailable, message)
                            .with_source(error)
                    })
                    .and_then(|result| {
                        let mut receipt = result.ok_or_else(|| failure("rule_receipt_missing"))?;
                        receipt.recall_state = owner.recall_state(&receipt)?;
                        Ok(receipt)
                    })
            };
            let released = lease.release(result.is_ok()).map_err(CognitionError::from);
            if result.is_err() {
                let root = owner.root();
                if root.join("pending.json").try_exists().unwrap_or(false) {
                    work::arm(&root);
                    crate::cognition::signal_memory_work();
                }
            }
            result.and_then(|receipt| released.map(|()| receipt))
        })
        .await
        .map_err(failure_source)?
    }

    fn pending_error(&self, error: CognitionError) -> CognitionError {
        if self
            .root()
            .join("pending.json")
            .try_exists()
            .unwrap_or(false)
        {
            CognitionError::new(
                CognitionCode::MemorySourceUnavailable,
                "Rule change is pending recovery.",
            )
            .with_source(error)
        } else {
            error
        }
    }

    fn root(&self) -> PathBuf {
        crate::cognition::explicit_memory_rules_root(&self.environment.memory_root(&self.data_root))
    }

    fn recall_state(&self, receipt: &RememberedRuleReceipt) -> CognitionResult<Option<String>> {
        if receipt.state != "active" {
            return Ok(None);
        }
        let inventory = Inventory::read(&self.root())?;
        let mut ready = false;
        if let Some(row) = inventory.find(&receipt.rule) {
            let binding = read_binding(
                &self.environment.memory_root(&self.data_root),
                &row.record_id,
            )?;
            if binding.is_some_and(|binding| binding.operation_id == receipt.operation_id) {
                let generation = resolve_active_generation(&self.data_root, &self.environment)?;
                let graph = crate::cognition::graph::GraphRepository::open(&generation.graph_path)?;
                let state = graph.rule_projection_ready(&row.record_id, &row.revision);
                let closed = graph.close();
                ready = state.and_then(|state| closed.map(|()| state))?;
            }
        }
        Ok(Some(if ready { "ready" } else { "pending" }.into()))
    }

    fn authority(&self) -> CognitionResult<()> {
        let generation = resolve_active_generation(&self.data_root, &self.environment)?;
        assert_mutation_authority(
            &self.data_root,
            &self.environment,
            &MemoryGenerationTarget::Active {
                expected_generation: generation.generation_id.clone(),
            },
            &generation,
        )?;
        ensure_data_authority(
            &self.data_root,
            &[
                &self.root(),
                &self.root().join("handles"),
                &self.root().join("capture-current"),
                &self.environment.consolidation_lock(&self.data_root),
            ],
        )
    }
}

fn failure(message: &str) -> CognitionError {
    CognitionError::new(CognitionCode::MemorySourceChanged, message)
}
fn failure_source(source: impl std::error::Error + Send + Sync + 'static) -> CognitionError {
    CognitionError::new(CognitionCode::MemorySourceUnavailable, source.to_string())
        .with_source(source)
}

/// Pending source changes are invisible until files, graph and receipt agree.
pub(super) fn rule_pending(
    memory_root: &std::path::Path,
    record_id: &str,
) -> CognitionResult<bool> {
    let root = crate::cognition::explicit_memory_rules_root(memory_root);
    let changing = match pending::read(&root) {
        Ok(pending::Pending::Change(change)) => change.entry.record_id == record_id,
        Ok(pending::Pending::Damaged(_)) | Err(_) => return Ok(true),
        Ok(pending::Pending::Absent) => false,
    };
    let captured_change = match captured_revision(memory_root, record_id)? {
        Some(revision) => {
            read_binding(memory_root, record_id)?.is_none_or(|binding| binding.revision != revision)
        }
        None => false,
    };
    Ok(changing || captured_change)
}

pub(super) fn captured_revision(
    memory_root: &std::path::Path,
    record_id: &str,
) -> CognitionResult<Option<String>> {
    journal::latest_capture_revision(
        &crate::cognition::explicit_memory_rules_root(memory_root),
        record_id,
    )
}
