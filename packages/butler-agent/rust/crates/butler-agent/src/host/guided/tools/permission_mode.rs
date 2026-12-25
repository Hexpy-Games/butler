//! An immutable permission snapshot for each tool-execution boundary.
use super::GuidedTools;
use butler_core::json::JsonDocument;
use butler_turn::btcc::{AccessMode, GuidedInvocation, ModelRoundToolCall, ToolExecutionError};

tokio::task_local! {
    static EXECUTION_ACCESS: AccessMode;
    static APPROVED_CAPABILITY: String;
}

impl GuidedTools {
    pub(super) fn access_mode(&self) -> AccessMode {
        EXECUTION_ACCESS
            .try_with(Clone::clone)
            .unwrap_or_else(|_| self.binding.access_mode.clone())
    }
}

pub(super) async fn execute(
    owner: &GuidedTools,
    invocation: GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
) -> Result<JsonDocument, ToolExecutionError> {
    owner
        .same_turn(invocation)
        .map_err(ToolExecutionError::Integrity)?;
    if invocation.cancellation.is_cancelled() {
        return Err(ToolExecutionError::Integrity(
            butler_turn::btcc::BtccError::relayed("turn_cancelled", "turn_cancelled"),
        ));
    }
    in_access(
        owner,
        invocation,
        Box::pin(super::execute::execute(owner, invocation, call)),
    )
    .await
    .map_err(ToolExecutionError::Integrity)?
}

/// Runs `future` under the run's current access mode and its permission snapshot.
pub(super) async fn in_access<F: std::future::Future>(
    owner: &GuidedTools,
    invocation: GuidedInvocation<'_>,
    future: F,
) -> Result<F::Output, butler_turn::btcc::BtccError> {
    let mode = owner
        .authority
        .execution_access(owner.binding.turn_id.clone())
        .await
        .map_err(butler_turn::btcc::BtccError::from)?
        .unwrap_or_else(|| owner.binding.access_mode.clone());
    let snapshot = super::permission_surface::snapshot(owner, invocation.turn, &mode).await?;
    Ok(super::permission_surface::scope(snapshot, EXECUTION_ACCESS.scope(mode, future)).await)
}

/// Runs a plan-mode command of a full-access turn contained, as a read-only turn would.
pub(super) async fn plan_command<F: std::future::Future>(
    owner: &GuidedTools,
    future: F,
) -> F::Output {
    if owner.binding.plan_mode && owner.access_mode() == AccessMode::FullAccess {
        EXECUTION_ACCESS.scope(AccessMode::ReadOnly, future).await
    } else {
        future.await
    }
}

pub(super) async fn approved(
    owner: &GuidedTools,
    occurrence: &str,
    capability: &str,
) -> Result<Option<AccessMode>, ToolExecutionError> {
    if !super::access::resumes(owner, occurrence) {
        return Ok(None);
    }
    owner
        .authority
        .approved_execution_access(
            owner
                .binding
                .authority_request_ref
                .clone()
                .unwrap_or_default(),
            owner.binding.turn_id.clone(),
            occurrence.into(),
            capability.into(),
        )
        .await
        .map_err(|e| ToolExecutionError::Integrity(e.into()))
}

pub(super) async fn with_approval<F: std::future::Future>(
    mode: Option<AccessMode>,
    capability: String,
    future: F,
) -> F::Output {
    match mode {
        Some(mode) => {
            APPROVED_CAPABILITY
                .scope(capability, EXECUTION_ACCESS.scope(mode, future))
                .await
        }
        None => future.await,
    }
}

/// Only the stored, allowed occurrence may retain its original tool admission.
pub(super) fn approved_capability(name: &str) -> bool {
    APPROVED_CAPABILITY
        .try_with(|capability| capability == name)
        .unwrap_or(false)
}
