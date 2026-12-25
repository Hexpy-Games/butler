//! Read current controls through the in-process App owner at child admission.
use butler_turn::{
    btcc::{AccessMode, BtccError, stored_binding_access_mode},
    workspace::StoredSessionBinding,
};
use std::sync::Arc;

pub(super) async fn current(
    binding: StoredSessionBinding,
    endpoint: Arc<crate::host::ActiveAppEndpoint>,
    run: Option<butler_turn::btcc::ScheduleRunContext>,
) -> Result<AccessMode, BtccError> {
    let schedule = run.filter(|r| !r.automation_id.is_empty());
    let chat = binding
        .transport_bindings
        .iter()
        .find(|b| b.transport == "app");
    if schedule.is_none() && chat.is_none() {
        return Ok(stored_binding_access_mode(&binding));
    }
    if let Some(run) = schedule {
        return schedule_access(&endpoint, run.automation_id)
            .await?
            .ok_or_else(|| {
                BtccError::relayed(
                    "delegation_parent_controls_unavailable",
                    "The schedule is unavailable.",
                )
            });
    }
    use butler_gateway::gateway::GatewaySessionControls;
    let application = endpoint.application().await.ok_or_else(|| {
        BtccError::relayed(
            "app_gateway_unavailable",
            "App gateway stopped before becoming ready.",
        )
    })?;
    let chat = chat.ok_or_else(invalid)?;
    let value = application
        .get_session_controls_view(chat.peer_id.clone())
        .await
        .map_err(|e| BtccError::relayed("delegation_parent_controls_unavailable", e.to_string()))?;
    AccessMode::parse(&value.controls.access_mode).ok_or_else(invalid)
}

/// One schedule's access mode as it is now; `None` when the id names no schedule.
pub(crate) async fn schedule_access(
    endpoint: &crate::host::ActiveAppEndpoint,
    automation_id: String,
) -> Result<Option<AccessMode>, BtccError> {
    let application = endpoint.application().await.ok_or_else(|| {
        BtccError::relayed(
            "app_gateway_unavailable",
            "App gateway stopped before becoming ready.",
        )
    })?;
    application
        .automation_access_mode(automation_id)
        .await
        .map_err(|e| BtccError::relayed("delegation_parent_controls_unavailable", e.to_string()))
}

fn invalid() -> BtccError {
    BtccError::relayed(
        "delegation_parent_controls_invalid",
        "Parent controls are unavailable.",
    )
}

/// The chat's backup models as Settings serve them now.
async fn chat_fallback(
    endpoint: Arc<crate::host::ActiveAppEndpoint>,
) -> Result<butler_turn::btcc::ModelFallback, BtccError> {
    use butler_gateway::gateway::GatewayApplication;
    let application = endpoint.application().await.ok_or_else(|| {
        BtccError::relayed(
            "app_gateway_unavailable",
            "App gateway stopped before becoming ready.",
        )
    })?;
    let settings = application
        .read_settings()
        .await
        .map_err(|e| BtccError::relayed("chat_fallback_unavailable", e.to_string()))?;
    serde_json::from_value(settings["model_fallback"].clone()).map_err(|_| {
        BtccError::relayed(
            "chat_fallback_invalid",
            "Chat backup models are unavailable.",
        )
    })
}

/// Assemble turn preparation with current parent controls resolved on demand.
pub(super) fn preparation(
    stores: &super::stores::RuntimeStores,
    repositories: butler_turn::btcc::BtccRepositories,
    observer: Arc<dyn butler_turn::conversation::ConversationAdmissionObserver>,
    context: Arc<dyn butler_turn::btcc::AdmissionContextPort>,
    models: Arc<dyn butler_turn::btcc::AdmissionModelCatalogPort>,
    endpoint: Arc<crate::host::ActiveAppEndpoint>,
) -> Arc<butler_turn::btcc::DefaultTurnPreparation> {
    let fallback_endpoint = endpoint.clone();
    Arc::new(
        butler_turn::btcc::DefaultTurnPreparation::new(
            stores.bindings.clone(),
            stores.conversations.clone(),
            repositories,
            observer,
            context,
            models,
        )
        .with_parent_access(Arc::new(move |binding, run| {
            Box::pin(current(binding, endpoint.clone(), run))
        }))
        .with_chat_fallback(Arc::new(move || {
            Box::pin(chat_fallback(fallback_endpoint.clone()))
        })),
    )
}
