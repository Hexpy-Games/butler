use std::sync::Arc;

use butler_models::models::ModelConfigurationClock;
use butler_runtime::operations::ServiceReadiness;
use butler_turn::btcc::BtccError;

use crate::host::app::gateway_lifecycle::{AppGatewayLifecycle, GatewayControlServer};
use crate::host::service::ingress::IngressDispatcher;
use crate::host::service::shutdown_trace::measure;
use crate::host::{
    ActiveAppEndpoint, AgentRuntime, ServiceConfiguration, SystemIdentity, app::self_api::SelfApi,
};

pub(super) async fn deliver_parent_results(
    endpoint: &ActiveAppEndpoint,
    subsessions: &butler_turn::btcc::SubsessionService,
    settled: &mut std::collections::HashSet<String>,
) -> Result<bool, BtccError> {
    let repository = subsessions.repository();
    let mut retry_pending = false;
    for pending in repository
        .pending_parent_inputs()
        .await
        .map_err(|error| failure(error.code(), error.message()))?
    {
        if pending.route != butler_turn::btcc::ParentResultRoute::ButlerApp {
            continue;
        }
        if settled.insert(pending.result_id.clone()) {
            #[cfg(feature = "e2e-fixtures")]
            super::result_hold::before_settlement().await?;
            if let Err(error) = subsessions.settle_parent_result(&pending).await {
                butler_core::diagnostic!(
                    "[native-btcc] Project parent settlement failed; delivering result code={}",
                    error.code()
                );
            }
        }
        let body = serde_json::to_value(&pending.input).map_err(|error| {
            failure("app_subsession_result_invalid", error.to_string()).with_source(error)
        })?;
        let Some(snapshot) = endpoint.snapshot() else {
            retry_pending = true;
            continue;
        };
        if snapshot.local_auth.required && snapshot.local_auth.token().is_none() {
            return Err(failure(
                "app_local_auth_unconfigured",
                "App local auth is not configured",
            ));
        }
        let Ok(response) = SelfApi::new(endpoint)
            .request(
                http::Method::POST,
                "/internal/subsession-result",
                Some(&body),
                None,
                None,
            )
            .await
        else {
            retry_pending = true;
            continue;
        };
        if !response.status().is_success() {
            retry_pending = true;
            continue;
        }
        #[cfg(feature = "e2e-fixtures")]
        super::result_hold::before_delivered().await?;
        subsessions
            .mark_result_delivered(pending.result_id.clone())
            .await?;
        settled.remove(&pending.result_id);
    }
    Ok(retry_pending)
}

pub(super) fn process_locale() -> String {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|key| std::env::var(key).ok())
        .unwrap_or_else(|| "C".into());
    let base = locale.split(['.', '@']).next().unwrap_or("C");
    if matches!(base, "" | "C" | "POSIX") {
        "en-US".into()
    } else {
        base.replace('_', "-")
    }
}

/// Whether this process holds the App's foreground lease on stdin: `service
/// run` decides by its `--detached` flag (`requested`), a start without a
/// command by the App's `BUTLER_APP_FOREGROUND_LEASE`.
pub(super) fn holds_foreground_lease(requested: Option<bool>) -> bool {
    requested.unwrap_or_else(|| std::env::var("BUTLER_APP_FOREGROUND_LEASE").as_deref() == Ok("1"))
}

pub(super) fn io(error: impl std::fmt::Display) -> BtccError {
    failure("native_service_io_failed", error.to_string())
}

pub(super) fn failure(code: impl Into<String>, message: impl Into<String>) -> BtccError {
    BtccError::relayed(code.into(), message)
}

pub(super) async fn close_runtime(runtime: Arc<AgentRuntime>) -> Result<(), BtccError> {
    match Arc::try_unwrap(runtime) {
        Ok(runtime) => runtime.close().await,
        Err(runtime) => {
            // A leaked Arc must not bypass producer drain and final storage close.
            let _ = runtime.close().await;
            Err(failure(
                "native_runtime_owner_leaked",
                "Native runtime has an owner after service shutdown",
            ))
        }
    }
}

pub(super) async fn open_writer(
    runtime: Arc<AgentRuntime>,
    data_root: std::path::PathBuf,
) -> Result<
    (
        Arc<AgentRuntime>,
        Arc<butler_gateway::gateway::TranscriptWriter>,
    ),
    BtccError,
> {
    match butler_gateway::gateway::TranscriptWriter::new(data_root, Arc::new(SystemIdentity)) {
        Ok(writer) => Ok((runtime, Arc::new(writer))),
        Err(error) => {
            let _ = close_runtime(runtime).await;
            Err(io(error))
        }
    }
}

/// Stops lifecycle admission, then drains App and inbound producers while
/// BTCC and transcript publication remain live.
pub(super) async fn close_serving(
    control: GatewayControlServer,
    gateway: &AppGatewayLifecycle,
    dispatcher: &IngressDispatcher,
    progress: &crate::host::ProgressPublisher,
) -> Result<(), BtccError> {
    control.stop_accepting();
    let admission = measure("app_admission", gateway.stop_accepting()).await;
    // Admission is fenced; control connection joins do not publish Turn state.
    let (turns, control_close) = tokio::join!(
        measure("turn_drain", dispatcher.close()),
        measure("control_close", control.close()),
    );
    let turns = turns.map_err(|e| failure(e.code, e.message));
    let control_close = control_close.map_err(|message| {
        failure("gateway_control_close_failed", message.to_string()).with_source(message)
    });
    let publication = measure("progress_reconcile", progress.reconcile())
        .await
        .map(|_| ());
    let app_close = measure("app_close", gateway.close()).await;
    admission
        .and(turns)
        .and(control_close)
        .and(publication)
        .and(app_close)
}

/// Hosts without owner-only modes use external ACL tools off the listener runtime.
pub(super) async fn capture_configuration(
    data: Option<&str>,
    home: &std::path::Path,
    installation: &crate::host::ResolvedInstallation,
) -> Result<crate::host::ServiceConfiguration, BtccError> {
    if butler_platform::secure_fs::OWNER_ONLY {
        return crate::host::ServiceConfiguration::capture(data, home, installation)
            .and_then(require_supported_data);
    }
    let data = data.map(str::to_owned);
    let home = home.to_path_buf();
    let installation = installation.clone();
    tokio::task::spawn_blocking(move || {
        crate::host::ServiceConfiguration::capture(data.as_deref(), &home, &installation)
            .and_then(require_supported_data)
    })
    .await
    .map_err(io)?
}

pub(super) async fn initialize_credentials(
    mut config: crate::host::ServiceConfiguration,
) -> Result<crate::host::ServiceConfiguration, BtccError> {
    if config.app.remote_socket().is_some() {
        let root = config.data_root.clone();
        tokio::task::spawn_blocking(move || {
            butler_models::models::sealed::enable(&root);
            butler_models::models::sealed::expire(&root)
        })
        .await
        .map_err(io)?
        .map_err(io)?;
    }
    if butler_platform::secure_fs::OWNER_ONLY {
        config.initialize_app_credentials();
        return Ok(config);
    }
    tokio::task::spawn_blocking(move || {
        config.initialize_app_credentials();
        config
    })
    .await
    .map_err(io)
}

pub(super) async fn acquire_instance(
    config: &crate::host::ServiceConfiguration,
    executable: std::path::PathBuf,
    supervised: bool,
) -> Result<crate::host::service::instance::InstanceGuard, BtccError> {
    let data = config.data_root.clone();
    let installation = config.installation.clone();
    let acquire = move || {
        crate::host::service::instance::InstanceGuard::acquire(
            &data,
            &executable,
            &installation,
            supervised,
        )
    };
    let (sender, receiver) = tokio::sync::oneshot::channel();
    tokio::task::spawn_blocking(move || {
        // Cancellation may precede completion of the starting record write.
        // Release an undelivered guard here, before this blocking job ends.
        if let Err(Ok(instance)) = sender.send(acquire()) {
            instance.release();
        }
    })
    .await
    .map_err(io)?;
    let instance = receiver.await.map_err(io)?;
    instance.map_err(|message| {
        failure("native_service_instance_unavailable", message.to_string()).with_source(message)
    })
}

// Refuse before instance locks, credentials or runtime owners can write to DATA.
fn require_supported_data(
    config: crate::host::ServiceConfiguration,
) -> Result<crate::host::ServiceConfiguration, BtccError> {
    use crate::host::runtime::storage_bootstrap::{FreshStorageError, is_unsupported_legacy_data};
    if is_unsupported_legacy_data(&config.data_root) {
        return Err(failure(
            "storage_bootstrap_failed",
            FreshStorageError::ExistingData(config.data_root).to_string(),
        ));
    }
    Ok(config)
}

/// Publish the grace deadline and executor record durably before admission.
pub(super) async fn publish_readiness(
    config: &ServiceConfiguration,
) -> Result<Arc<ServiceReadiness>, BtccError> {
    let root = config.data_root.clone();
    let now_ms = SystemIdentity.now_epoch_millis();
    let now_iso = SystemIdentity.now_iso();
    tokio::task::spawn_blocking(move || {
        ServiceReadiness::startup_grace(&root, now_ms).map_err(io)?;
        ServiceReadiness::publish(&root, &now_iso, now_ms)
            .map(Arc::new)
            .map_err(io)
    })
    .await
    .map_err(io)?
}

/// Build process context and open canonical stores before serving requests.
pub(super) async fn open_runtime(
    config: &crate::host::ServiceConfiguration,
    user_home: &std::path::Path,
    unclean_previous_exit: bool,
    stop: &super::StopSignal,
    correction: crate::host::runtime::startup_trace::CorrectionSender,
    app_endpoint: &Arc<crate::host::app::gateway_lifecycle::ActiveAppEndpoint>,
) -> Result<Arc<AgentRuntime>, BtccError> {
    use crate::host::{ProcessEnvironment, RuntimePaths};
    let os_release = butler_platform::instance::os_release().map_err(io)?;
    let environment = ProcessEnvironment::capture(&config.data_root, user_home, &os_release);
    let worker_profiles = Arc::new(crate::host::AppWorkerProfileReader::new(
        app_endpoint.clone(),
    ));
    Ok(Arc::new(
        AgentRuntime::open(
            RuntimePaths {
                data_root: config.data_root.clone(),
                requested_data_root: config.requested_data_root.clone(),
                installation_root: config.installation.root().to_path_buf(),
                executable_path: config.installation.executable().to_path_buf(),
                resource_root: config.installation.resources().to_path_buf(),
                workspace_root: config.data_root.clone(),
                unclean_previous_exit,
            },
            config.app.db_path.clone(),
            config.installation.clone(),
            environment,
            &process_locale(),
            worker_profiles,
            (app_endpoint.clone(), stop.cancellation(), correction),
        )
        .await?,
    ))
}
