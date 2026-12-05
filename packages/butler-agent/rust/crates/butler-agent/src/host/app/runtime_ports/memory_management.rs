use butler_gateway::gateway::AppMemoryCommand::{DeleteLesson, Lessons, LessonsExport};
use butler_gateway::gateway::{
    AppIdentityClock, AppMemoryCommand, AppMemoryPort, ApplicationFuture, GatewayApplicationError,
    MemoryEventSink,
};
use butler_memory::{
    cognition::{RememberedRuleOwner, RememberedRuleTarget},
    management::MemoryManagement,
};
mod actions;
mod consolidation;
mod instructions;
mod lessons;
mod patterns;
mod resets;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub(crate) struct AppMemoryManagement {
    owner: Arc<MemoryManagement>,
    daily: Arc<crate::host::memory_jobs::daily::DailyCognitionJobs>,
    instructions: Arc<RememberedRuleOwner>,
    profile: Arc<butler_memory::profile::ProfileService>,
    shutdown: CancellationToken,
    clock: Arc<dyn AppIdentityClock>,
    jobs: Arc<Mutex<HashMap<String, CancellationToken>>>,
    instruction_count: Arc<Mutex<Option<(u64, u64)>>>,
}

impl AppMemoryManagement {
    pub(in crate::host) fn new(
        owner: Arc<MemoryManagement>,
        daily: Arc<crate::host::memory_jobs::daily::DailyCognitionJobs>,
        instructions: Arc<RememberedRuleOwner>,
        profile: Arc<butler_memory::profile::ProfileService>,
        shutdown: CancellationToken,
        clock: Arc<dyn AppIdentityClock>,
    ) -> Self {
        Self {
            owner,
            instructions,
            profile,
            shutdown,
            clock,
            jobs: daily.gate.jobs.clone(),
            daily,
            instruction_count: Arc::new(Mutex::new(None)),
        }
    }

    pub(crate) fn for_runtime(
        runtime: &crate::host::runtime::AgentRuntime,
        clock: Arc<dyn AppIdentityClock>,
    ) -> Self {
        Self::new(
            runtime.memory_management.clone(),
            runtime.daily_cognition.clone(),
            runtime.memory_writes.clone(),
            runtime.profile.clone(),
            runtime.service_shutdown.clone(),
            clock,
        )
    }

    async fn execute_inner(
        self,
        command: AppMemoryCommand,
        sink: MemoryEventSink,
        cancellation: CancellationToken,
    ) -> Result<Value, GatewayApplicationError> {
        match command {
            AppMemoryCommand::Consolidation => self
                .daily
                .gate
                .view()
                .await
                .map_err(GatewayApplicationError::internal_from),
            AppMemoryCommand::RunConsolidation { operation_id } => {
                self.start_consolidation(operation_id).await
            }
            AppMemoryCommand::EndSession { session_id } => {
                self.instructions
                    .end_session(session_id)
                    .await
                    .map_err(instructions::instruction_error)?;
                sink(json!({"kind":"instructions"})).await?;
                Ok(json!({"ok":true}))
            }
            AppMemoryCommand::Instructions => self.list_instructions().await,
            AppMemoryCommand::LessonsDigest => self.lessons_digest().await,
            cmd @ (Lessons | LessonsExport | DeleteLesson { .. }) => self.lesson_command(cmd).await,
            command @ (AppMemoryCommand::Patterns
            | AppMemoryCommand::PatternProposals
            | AppMemoryCommand::DeletePattern { .. }
            | AppMemoryCommand::DecidePattern { .. }
            | AppMemoryCommand::UnmuteTopic { .. }) => {
                self.pattern_command(command, sink, cancellation).await
            }
            command @ (AppMemoryCommand::RememberInstruction { .. }
            | AppMemoryCommand::PendingInstructions { .. }
            | AppMemoryCommand::ApplyPendingInstruction { .. }
            | AppMemoryCommand::DeleteInstruction { .. }) => {
                self.change_instruction(command, sink, cancellation).await
            }
            AppMemoryCommand::Project { project_id } => {
                self.project(project_id, cancellation).await
            }
            command @ (AppMemoryCommand::ResetChat { .. }
            | AppMemoryCommand::Reextract { .. }
            | AppMemoryCommand::ResetProfile { .. }
            | AppMemoryCommand::ResetProject { .. }
            | AppMemoryCommand::ResetComputer { .. }
            | AppMemoryCommand::ResetStatus { .. }) => self.reset_command(command, sink).await,
            AppMemoryCommand::Inventory => self.inventory(self.owner.inventory(), false).await,
            AppMemoryCommand::Check => {
                self.inventory(
                    self.owner
                        .refresh(self.clock.now_iso(), cancellation)
                        .await
                        .map_err(error)?,
                    true,
                )
                .await
            }
            AppMemoryCommand::Status { operation_id } => self.cleanup_status(operation_id).await,
            AppMemoryCommand::Cancel { operation_id } => {
                let jobs = self
                    .jobs
                    .lock()
                    .map_err(|_| GatewayApplicationError::internal())?;
                if let Some(token) = jobs.get(&operation_id) {
                    token.cancel();
                }
                Ok(json!({"operation_id":operation_id,"cancellation_requested":true}))
            }
            AppMemoryCommand::Cleanup {
                operation_id,
                inventory_revision,
            } => {
                self.start_cleanup(operation_id, inventory_revision, sink)
                    .await
            }
        }
    }

    async fn drive(
        self,
        id: String,
        revision: u64,
        token: CancellationToken,
        sink: MemoryEventSink,
    ) {
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let publish = Arc::new(move |result| {
            let _ = sender.send(result);
        });
        let owner = self.owner.clone();
        let operation_id = id.clone();
        let mut worker =
            tokio::spawn(
                async move { owner.cleanup(operation_id, revision, token, publish).await },
            );
        loop {
            tokio::select! {
                value = receiver.recv() => {
                    if let Some(result) = value {
                        if let Ok(value) = serde_json::to_value(result) { let _ = sink(value).await; }
                    } else { break; }
                }
                result = &mut worker => {
                    // Drain the final durable transition before detaching the operation.
                    while let Ok(result) = receiver.try_recv() {
                        if let Ok(value) = serde_json::to_value(result) { let _ = sink(value).await; }
                    }
                    if let Ok(Err(_)) = result
                        && let Ok(Some(receipt)) = self.owner.cleanup_status(id.clone()).await
                        && let Ok(value) = serde_json::to_value(receipt) {
                        let _ = sink(value).await;
                    }
                    break;
                }
            }
        }
        if let Ok(mut jobs) = self.jobs.lock() {
            jobs.remove(&id);
        }
    }
}

impl AppMemoryPort for AppMemoryManagement {
    fn proposals_changed(&self) -> Option<Arc<tokio::sync::Notify>> {
        Some(self.daily.patterns().proposals_changed())
    }
    fn execute(
        &self,
        command: AppMemoryCommand,
        events: MemoryEventSink,
        cancellation: CancellationToken,
    ) -> ApplicationFuture<Value> {
        Box::pin(self.clone().execute_inner(command, events, cancellation))
    }
}

fn encode(value: impl serde::Serialize) -> Result<Value, GatewayApplicationError> {
    serde_json::to_value(value).map_err(GatewayApplicationError::internal_from)
}

fn error(source: std::io::Error) -> GatewayApplicationError {
    let reason = match source.to_string().as_str() {
        "Inventory changed" => "inventory_changed",
        "Re-extraction is not due" => "reextract_not_due",
        "Memory is in use" => "writer_busy",
        "Operation ID conflicts" => "operation_id_conflict",
        "Active v2 generation is required" => "generation_required",
        _ => "io_failure",
    };
    butler_core::diagnostic!(
        "[memory-management] operation_unavailable reason={reason} kind={:?}",
        source.kind()
    );
    public_error(
        409,
        "memory_operation_unavailable",
        "Memory operation unavailable.",
    )
    .with_source(source)
}

fn public_error(status: u16, code: &str, message: &str) -> GatewayApplicationError {
    GatewayApplicationError::Public {
        status,
        code: code.into(),
        message: message.into(),
        source: None,
    }
}
