use butler_gateway::gateway::{AppBackgroundRun, AppBackgroundRunResult, GatewayApplicationError};
use butler_turn::btcc::{
    BACKGROUND_TRANSPORT, Peer, PeerKind, Sender, SessionRole as TurnRole, TurnMessage,
    TurnOutcomeKind, TurnRequest, TurnRoute, TurnTrigger, VerifiedExecutionControls,
};
use butler_turn::workspace::{
    OwnOptional, SessionLifecycleState, SessionRole, SessionTransportBinding, UpsertSessionBinding,
};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::AppSubsessions;

pub(super) async fn run(
    this: &AppSubsessions,
    run: AppBackgroundRun,
) -> Result<AppBackgroundRunResult, GatewayApplicationError> {
    let controls = run
        .controls
        .verify()
        .map_err(GatewayApplicationError::internal_from)?;
    let folder = butler_turn::workspace::chat_folder(&this.data_root, &run.session_id);
    tokio::fs::create_dir_all(&folder)
        .await
        .map_err(GatewayApplicationError::internal_from)?;
    let workspace = folder.to_string_lossy().into_owned();
    bind(this, &run.session_id, &controls.model_ref, &workspace).await?;
    let hard_deadline = run.hard_deadline;
    let request = request(run, &controls, workspace);
    let turn_id = request.turn_id.clone();
    let session_id = request.session_id.clone();
    let cancellation = request.preparation_cancellation.clone();
    let execution = this.btcc.run_turn(request);
    tokio::pin!(execution);
    let result = tokio::select! {
        result = tokio::time::timeout(hard_deadline, &mut execution) => result.ok(),
        () = this.shutdown.cancelled() => None,
    };
    let result = if let Some(result) = result {
        result
            .map_err(GatewayApplicationError::internal_from)
            .and_then(|outcome| {
                let text = match outcome.result {
                    TurnOutcomeKind::Delivered(delivered) => delivered.content,
                    TurnOutcomeKind::AlreadyDelivered(delivered) => delivered.content,
                    _ => {
                        return Err(unavailable(
                            "background_run_unfinished",
                            "Background run did not finish.",
                        ));
                    }
                };
                Ok(AppBackgroundRunResult { text })
            })
    } else {
        cancellation.cancel();
        this.btcc.interrupt_turn(&turn_id);
        let _ = execution.await;
        Err(unavailable(
            "background_run_interrupted",
            "Background run was interrupted.",
        ))
    };
    crate::host::guided::tools::close_owner(&this.app_endpoint, &this.data_root, &session_id).await;
    let jobs = this.app_endpoint.background_commands();
    jobs.stop_agent(&session_id).await;
    result
}

async fn bind(
    this: &AppSubsessions,
    session_id: &str,
    model_ref: &str,
    workspace: &str,
) -> Result<(), GatewayApplicationError> {
    let metadata = json!({"appSessionKind":"background","runtimePolicy":{"trackingMode":"none"}});
    this.bindings
        .upsert(UpsertSessionBinding {
            session_id: session_id.into(),
            role: SessionRole::Butler,
            project_id: None,
            app_project_id: OwnOptional::Null,
            ledger_project_id: OwnOptional::Null,
            workspace_path: workspace.into(),
            runtime_adapter_id: "btcc-turn-runtime".into(),
            model_provider_id: model_ref
                .split_once('/')
                .map_or(model_ref, |(provider, _)| provider)
                .into(),
            model_ref: model_ref.into(),
            runtime_session_ref: None,
            provider_thread_ref: None,
            transport_bindings: vec![SessionTransportBinding {
                transport: BACKGROUND_TRANSPORT.into(),
                account_id: "local".into(),
                peer_id: session_id.into(),
                thread_id: None,
            }],
            lifecycle_state: Some(SessionLifecycleState::Active),
            created_at: None,
            updated_at: None,
            last_active_at: None,
            metadata: metadata.as_object().cloned(),
        })
        .await
        .map_err(GatewayApplicationError::internal_from)?;
    Ok(())
}

fn request(
    run: AppBackgroundRun,
    controls: &VerifiedExecutionControls,
    workspace: String,
) -> TurnRequest {
    let app_context = json!({
        "session":{"id":run.session_id},
        "contentParts":[{"type":"text","text":run.prompt}],
        "scheduleRun": controls.schedule_run,
    });
    TurnRequest {
        event_id: run.turn_id.clone(),
        recovery_attempt: None,
        session_id: run.session_id.clone(),
        transport: BACKGROUND_TRANSPORT.into(),
        account_id: "local".into(),
        peer: Peer {
            kind: PeerKind::Dm,
            id: run.session_id,
            parent_id: None,
        },
        sender: Sender {
            id: "local".into(),
            display_name: None,
        },
        message: TurnMessage {
            id: run.turn_id.clone(),
            content: run.prompt,
            timestamp: chrono::Utc::now().to_rfc3339(),
            attachments: Vec::new(),
            image_admission: None,
        },
        turn_id: run.turn_id,
        trigger: TurnTrigger::UserMessage,
        route: TurnRoute {
            role: TurnRole::Butler,
            workspace_path: workspace,
            project_id: None,
            reason: Some("background-run".into()),
        },
        progress_destination: None,
        execution_controls: Some(run.controls),
        empty_response_policy: Some("safe_fallback".into()),
        app_turn_context: Some(app_context),
        authority_request_ref: None,
        authority_client_message_id: None,
        app_queue_claim_id: None,
        resume: false,
        preparation_cancellation: CancellationToken::new(),
    }
}

fn unavailable(code: &str, message: &str) -> GatewayApplicationError {
    GatewayApplicationError::Public {
        status: 503,
        code: code.into(),
        message: message.into(),
        source: None,
    }
}
