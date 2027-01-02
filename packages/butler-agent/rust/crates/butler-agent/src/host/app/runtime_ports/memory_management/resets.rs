//! Authenticated reset jobs return a durable operation identity immediately.
use super::*;
impl AppMemoryManagement {
    pub(super) async fn reset_command(
        self,
        command: AppMemoryCommand,
        sink: MemoryEventSink,
    ) -> Result<Value, GatewayApplicationError> {
        match command {
            AppMemoryCommand::ResetChat {
                operation_id,
                inventory_revision,
            } => {
                self.start_reset(operation_id, inventory_revision, false, None, None, sink)
                    .await
            }
            AppMemoryCommand::Reextract {
                operation_id,
                inventory_revision,
            } => self.start_reextract(operation_id, inventory_revision).await,
            AppMemoryCommand::ResetProfile {
                operation_id,
                inventory_revision,
            } => {
                self.start_reset(operation_id, inventory_revision, true, None, None, sink)
                    .await
            }
            AppMemoryCommand::ResetProject {
                operation_id,
                inventory_revision,
                project_id,
            } => {
                self.start_reset(
                    operation_id,
                    inventory_revision,
                    false,
                    Some(project_id),
                    None,
                    sink,
                )
                .await
            }
            AppMemoryCommand::ResetComputer {
                operation_id,
                inventory_revision,
                computer_id,
            } => {
                self.start_reset(
                    operation_id,
                    inventory_revision,
                    false,
                    None,
                    Some(format!("computer:{computer_id}")),
                    sink,
                )
                .await
            }
            AppMemoryCommand::ResetStatus { operation_id } => {
                self.read_reset_status(operation_id).await
            }
            _ => Err(GatewayApplicationError::internal()),
        }
    }

    pub(super) async fn read_reset_status(
        &self,
        id: String,
    ) -> Result<Value, GatewayApplicationError> {
        encode(
            self.owner
                .reset_status(id)
                .await
                .map_err(error)?
                .ok_or_else(|| {
                    public_error(404, "memory_operation_not_found", "Operation not found.")
                })?,
        )
    }

    pub(super) async fn start_reset(
        self,
        operation_id: String,
        inventory_revision: u64,
        profile_reset: bool,
        project_id: Option<String>,
        origin: Option<String>,
        sink: MemoryEventSink,
    ) -> Result<Value, GatewayApplicationError> {
        let gate = self.daily.gate.clone();
        let admission = gate.admission.lock().await;
        if gate.active().is_some() {
            return Err(error(std::io::Error::other("Memory is in use")));
        }
        let wipe_lessons = !profile_reset && origin.is_none();
        let receipt = if profile_reset {
            self.owner
                .begin_profile_reset(operation_id.clone(), inventory_revision)
                .await
        } else {
            self.owner
                .begin_conversation_reset(
                    operation_id.clone(),
                    inventory_revision,
                    project_id.clone(),
                    origin,
                )
                .await
        }
        .map_err(error)?;
        if ["complete", "cancelled"].contains(&receipt.phase.as_str()) {
            return encode(receipt);
        }
        let token = self.shutdown.child_token();
        {
            let mut jobs = self
                .jobs
                .lock()
                .map_err(|_| GatewayApplicationError::internal())?;
            if jobs.contains_key(&operation_id) {
                return encode(receipt);
            }
            jobs.insert(operation_id.clone(), token.clone());
        }
        let response = encode(receipt.clone())?;
        drop(admission);
        tokio::spawn(self.drive_reset(
            operation_id,
            profile_reset,
            wipe_lessons,
            project_id,
            token,
            receipt,
            sink,
        ));
        Ok(response)
    }

    async fn start_reextract(
        self,
        id: String,
        revision: u64,
    ) -> Result<Value, GatewayApplicationError> {
        let gate = self.daily.gate.clone();
        let admission = gate.admission.lock().await;
        if gate.active().is_some() {
            return Err(error(std::io::Error::other("Memory is in use")));
        }
        let receipt = self
            .owner
            .begin_reextract(id.clone(), revision)
            .await
            .map_err(error)?;
        if receipt.phase != "preparing"
            || gate
                .jobs
                .lock()
                .map_err(|_| GatewayApplicationError::internal())?
                .contains_key(&id)
        {
            return encode(receipt);
        }
        let response = encode(receipt.clone())?;
        drop(admission);
        let owner = self.owner.clone();
        let consumer = self.daily.consumer.clone();
        let shutdown = self.shutdown.clone();
        tokio::spawn(async move {
            crate::host::memory_jobs::drive_reextract(&owner, &consumer, &gate, receipt, &shutdown)
                .await;
        });
        Ok(response)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "The wipe flag carries reset origin after admission"
    )]
    async fn drive_reset(
        self,
        operation_id: String,
        profile_reset: bool,
        wipe_lessons: bool,
        project_id: Option<String>,
        token: CancellationToken,
        receipt: butler_memory::management::ResetResult,
        sink: MemoryEventSink,
    ) {
        if let Ok(value) = encode(receipt) {
            let _ = sink(value).await;
        }
        let result = if profile_reset {
            crate::host::memory_jobs::reset_profile(
                &self.owner,
                &self.profile,
                operation_id.clone(),
                token,
            )
            .await
        } else if project_id.is_some() {
            self.owner
                .reset_project(operation_id.clone(), self.instructions.clone(), token)
                .await
        } else {
            self.owner
                .reset_conversations(operation_id.clone(), token)
                .await
        };
        if result.is_ok() {
            let data_root = self.daily.data_root().to_owned();
            let paths = self.daily.paths.clone();
            let wiped = tokio::task::spawn_blocking(move || {
                if wipe_lessons {
                    butler_memory::cognition::wipe_feedback(
                        &data_root,
                        &paths,
                        project_id.as_deref(),
                    )
                } else {
                    butler_memory::cognition::wipe_set_aside(&data_root, &paths)
                }
            })
            .await;
            let code = match wiped {
                Ok(Ok(())) => None,
                Ok(Err(error)) => Some(error.code()),
                Err(_) => {
                    Some(butler_memory::cognition::CognitionCode::MemoryFeedbackFailed.as_str())
                }
            };
            if let Some(code) = code {
                butler_core::diagnostic!("{code}");
            }
        }
        let result = match result {
            Ok(result) => Some(result),
            Err(error) => self.failed_reset(&operation_id, error).await,
        };
        if let Some(result) = result
            && let Ok(value) = encode(result)
        {
            let _ = sink(value).await;
        }
        if let Ok(mut jobs) = self.jobs.lock() {
            jobs.remove(&operation_id);
        }
    }

    async fn failed_reset(
        &self,
        id: &str,
        error: std::io::Error,
    ) -> Option<butler_memory::management::ResetResult> {
        butler_core::diagnostic!("[memory-reset-job] operation_id={id} error={error}");
        self.owner.reset_status(id.into()).await.ok().flatten()
    }
}
