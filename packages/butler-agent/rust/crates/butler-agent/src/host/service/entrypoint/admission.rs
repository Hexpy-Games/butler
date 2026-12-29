//! Native session admission prepared before either service listener begins serving.

use std::sync::Arc;

use butler_gateway::gateway::{InboundQueue, TranscriptWriter};
use butler_turn::btcc::BtccError;
use serde_json::json;

use super::support::failure;
use crate::host::service::{
    delivery::AppDelivery, ingress::IngressDispatcher, instance::InstanceGuard,
    restart_handoff::RestartHandoff,
};
use crate::host::{AgentRuntime, ProgressPublisher, ServiceConfiguration, require_model_ref};

pub(super) struct Admission {
    pub session_id: String,
    pub progress: Arc<ProgressPublisher>,
    pub queue: Arc<InboundQueue>,
    pub dispatcher: IngressDispatcher,
}

pub(super) async fn prepare(
    runtime: &AgentRuntime,
    config: &ServiceConfiguration,
    writer: Arc<TranscriptWriter>,
    instance: &InstanceGuard,
    stop: &super::StopSignal,
    background_commands: Arc<butler_runtime::background_commands::BackgroundCommands>,
) -> Result<Admission, BtccError> {
    stop.check_startup()?;
    let bootstrap = config
        .bootstrap_butler_session(&runtime.bindings, &runtime.collation)
        .await?;
    stop.check_startup()?;
    let binding = bootstrap.binding;
    if bootstrap.newly_registered {
        writer
            .append_lifecycle(
                binding.session_id.clone(),
                "butler".into(),
                "active".into(),
                Some("native-butler-bootstrap".into()),
                json!({"projectId":binding.project_id,"workspacePath":binding.workspace_path}),
            )
            .await
            .map_err(|e| failure(e.code(), e.message()))?;
    }
    config.persist_session_pointer(&binding.session_id)?;
    require_model_ref(&binding)?;
    let progress = Arc::new(ProgressPublisher::new(
        runtime.progress.clone(),
        writer.clone(),
        runtime.subsessions.clone(),
    ));
    let queue = runtime.inbound_queue.clone();
    let restart_handoff = Arc::new(RestartHandoff::new(
        runtime.restart_tool_journal.clone(),
        runtime.restart_effect_journal.clone(),
        config.installation.clone(),
        config.data_root.clone(),
        instance.restart_identity(),
    ));
    super::recover_inbound_queue(queue.clone()).await?;
    stop.check_startup()?;
    background_commands.stops_with(stop.cancellation().clone());
    let dispatcher = IngressDispatcher::new(
        queue.clone(),
        runtime.btcc.clone(),
        runtime.authority.clone(),
        runtime.bindings.clone(),
        config.data_root.clone(),
        Arc::new(AppDelivery::new(writer, progress.clone())),
        runtime.subsessions.clone(),
        background_commands,
        restart_handoff,
        runtime.models.configuration.clone(),
        runtime.mcp_client.clone(),
        runtime.restart_tool_journal.clone(),
    );
    dispatcher
        .recover_interrupted(stop.cancellation())
        .await
        .map_err(|error| failure(error.code, error.message))?;
    if let Err(error) = runtime.btcc.recover_answered().await {
        butler_core::diagnostic!("warning: answered recovery failed: {}", error.code());
    }
    stop.check_startup()?;
    attach_reset(runtime, &dispatcher, stop);
    Ok(Admission {
        session_id: binding.session_id,
        progress,
        queue,
        dispatcher,
    })
}

fn attach_reset(runtime: &AgentRuntime, dispatcher: &IngressDispatcher, stop: &super::StopSignal) {
    let reset_stop = stop.clone();
    runtime.data_reset.attach(
        dispatcher.shutdown_token(),
        Arc::new(move || reset_stop.request_controlled()),
    );
}

pub(super) async fn cancel_reset_queue(
    runtime: &AgentRuntime,
    queue: &InboundQueue,
) -> Result<(), BtccError> {
    if runtime.data_reset.resetting() {
        queue
            .cancel_pending_async()
            .await
            .map_err(super::support::io)?;
    }
    Ok(())
}
