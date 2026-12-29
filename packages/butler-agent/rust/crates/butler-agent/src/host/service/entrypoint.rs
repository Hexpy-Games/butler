//! Native App HTTP and durable file-queue entrypoint with one shutdown sequence.

use std::{collections::HashSet, sync::Arc};

use butler_gateway::gateway::TranscriptWriter;
use butler_models::models::ModelConfigurationClock;
use butler_turn::btcc::BtccError;

use crate::host::app::gateway_lifecycle::{
    ActiveAppEndpoint, AppGatewayLifecycle, ControlOwners, GatewayControlServer,
    local_auth_unconfigured,
};
use crate::host::service::{foreground_lease::ForegroundLease, ingress::IngressDispatcher};
mod admission;
mod maintenance;
mod output_leftovers;
mod poll;
mod startup;
mod stop_signal;
mod structured_logs;
pub(crate) use startup::STARTUP_TIMEOUT;
#[cfg(feature = "e2e-fixtures")]
mod result_hold;
mod storage_health;
mod support;
use crate::host::{AgentRuntime, ResolvedInstallation, ServiceConfiguration, SystemIdentity};
use poll::{PollOwners, PollShutdown, poll_service};
use stop_signal::{START_CANCELLED, StopSignal};
use support::{close_runtime, close_serving, failure, holds_foreground_lease, io};

/// The product binary's sole entrypoint; domains remain crate-private.
///
/// Returns the bound session once the service stops on request (`None` when
/// the stop ended startup first). An exit nobody asked for is an error, so the
/// process exits non-zero and its supervisor replaces it.
pub(crate) async fn run_native_service(
    installation: ResolvedInstallation,
) -> Result<Option<String>, crate::host::HostError> {
    run(installation, None, None, ServiceLogMode::desktop())
        .await
        .map_err(|error| format!("{}: {}", error.code(), error.message()))
        .map_err(crate::host::HostError::from)
}

pub(crate) async fn run_native_service_with_options(
    installation: ResolvedInstallation,
    explicit_data: Option<String>,
    detached: bool,
    quiet: bool,
) -> Result<Option<String>, crate::host::HostError> {
    let foreground_lease = if detached { Some(false) } else { None };
    run(
        installation,
        explicit_data.as_deref(),
        foreground_lease,
        ServiceLogMode::cli(quiet),
    )
    .await
    .map_err(|error| format!("{}: {}", error.code(), error.message()))
    .map_err(crate::host::HostError::from)
}

mod logs;
use logs::ServiceLogMode;

async fn run(
    installation: ResolvedInstallation,
    explicit_data: Option<&str>,
    foreground_lease: Option<bool>,
    logs: ServiceLogMode,
) -> Result<Option<String>, BtccError> {
    // Before the instance record exists: a stop can only target this process
    // once the record is published, and it must never find the signal's
    // default action (death by SIGTERM) in place.
    let version = super::diagnostics::version(&installation);
    super::diagnostics::lifecycle(&version, "start", "service_start", "Service is starting.");
    let stop = StopSignal::listen(version.clone()).map_err(|source| {
        let error = io(source);
        super::diagnostics::lifecycle(
            &version,
            "exit",
            error.code(),
            "Service could not install shutdown handling.",
        );
        error
    })?;
    let (ready, initialized) = tokio::sync::oneshot::channel();
    let (correction, timing) =
        tokio::sync::watch::channel(crate::host::runtime::startup_trace::Correction::Pending);
    let service = Box::pin(structured_logs::run_until_stopped(
        installation,
        explicit_data,
        foreground_lease,
        logs,
        &stop,
        (ready, correction.clone()),
    ));
    let result = startup::until_ready(service, initialized, timing, &stop).await;
    let result = stop.settle(result, |line| logs.problem(line));
    if let Err(error) = &result {
        logs.causes(error);
    }
    let code = result
        .as_ref()
        .err()
        .map_or("requested_stop", BtccError::code);
    super::diagnostics::lifecycle(
        &version,
        "exit",
        code,
        if result.is_ok() {
            "Service stopped on request."
        } else {
            "Service exited unexpectedly; its supervisor must restart it."
        },
    );
    result
}

/// Admission and dispatcher tasks have ended before BTCC closes its services.
/// The transcript lane outlives all producers and is joined last.
async fn close_after_serve(
    runtime: Arc<AgentRuntime>,
    writer: &TranscriptWriter,
    result: Result<String, BtccError>,
) -> Result<String, BtccError> {
    let runtime_close =
        super::shutdown_trace::measure("runtime_close", close_runtime(runtime)).await;
    let transcript_close = super::shutdown_trace::measure("transcript_close", writer.close())
        .await
        .map_err(|e| failure(e.code(), e.message()));
    match result {
        Err(error) => Err(error),
        Ok(session) => runtime_close.and(transcript_close).map(|()| session),
    }
}

/// Without its token the App gateway refuses every client
/// (`local_auth_unconfigured`, fail closed); the log says which file failed
/// and why.
fn report_credential_errors(config: &ServiceConfiguration, logs: ServiceLogMode) {
    for error in config.app.credential_errors() {
        logs.problem(&format!(
            "[native-app] local auth unavailable {}",
            error.diagnostic()
        ));
    }
}

/// Starts the App gateway and logs its outcome: `ready` only when it serves
/// clients. Without its token it stays up refusing every client
/// (`local_auth_unconfigured`), which is logged as a problem, not as ready.
async fn start_app_gateway(
    gateway: &AppGatewayLifecycle,
    config: &ServiceConfiguration,
    endpoint: &ActiveAppEndpoint,
    logs: ServiceLogMode,
    listener: Option<tokio::net::TcpListener>,
) -> Result<(), BtccError> {
    reap_background_orphans(&config.data_root).await;
    gateway.start_initial(&config.app, listener).await?;
    if let Some(active) = endpoint.snapshot() {
        let endpoint = match active.base_url {
            Some(url) => format!("address={url}"),
            None => config
                .app
                .remote_socket()
                .map_or_else(String::new, |socket| {
                    format!("socket={}", socket.path.display())
                }),
        };
        if local_auth_unconfigured(&active.local_auth) {
            logs.problem(&format!(
                "[native-app] refusing clients {endpoint} code=local_auth_unconfigured"
            ));
        } else {
            logs.write(&format!("[native-app] ready {endpoint}"));
        }
    }
    Ok(())
}

/// Background command groups a crash left running end before the first job starts.
async fn reap_background_orphans(data_root: &std::path::Path) {
    let data = data_root.to_path_buf();
    let reaped =
        tokio::task::spawn_blocking(move || butler_platform::background_process::reap_all(&data))
            .await;
    if !matches!(reaped, Ok(Ok(()))) {
        eprintln!("Background command reap failed");
    }
}

/// Self-repair of the user's `butler` command.
async fn repair_cli_launcher(config: &ServiceConfiguration, logs: ServiceLogMode) {
    use crate::host::service::cli_launcher::{LauncherRepair, repair};
    if config.installation.store_build() {
        return;
    }
    let data_root = config.data_root.clone();
    let installation = config.installation.clone();
    let repair = tokio::task::spawn_blocking(move || {
        let change = repair(&data_root, &installation)?;
        if change == LauncherRepair::Created
            && std::env::var("BUTLER_APP_SHELL_REGISTRATION").as_deref() == Ok("1")
            && let Err(error) = butler_platform::service_registration::register_data_bin(&data_root)
        {
            logs.write(&format!("[native-cli] PATH registration failed: {error}"));
        }
        Ok(change)
    })
    .await
    .map_err(std::io::Error::other)
    .and_then(|result| result);
    match repair {
        Ok(LauncherRepair::Absent | LauncherRepair::NotInstalled | LauncherRepair::Current) => {}
        Ok(LauncherRepair::Created) => logs.write("[native-cli] launcher created"),
        Ok(LauncherRepair::Updated) => logs.write("[native-cli] launcher updated"),
        Ok(LauncherRepair::ReplacedStale) => logs.write("[native-cli] stale launcher replaced"),
        Ok(LauncherRepair::Foreign) => {
            logs.write("[native-cli] bin/butler is not a Butler launcher; left unchanged");
        }
        Err(error) => logs.write(&format!("[native-cli] launcher repair failed: {error}")),
    }
}

async fn serve(
    runtime: Arc<AgentRuntime>,
    app: (
        Arc<ActiveAppEndpoint>,
        Option<tokio::net::TcpListener>,
        tokio::sync::oneshot::Sender<()>,
    ),
    config: &ServiceConfiguration,
    writer: Arc<TranscriptWriter>,
    instance: &mut crate::host::service::instance::InstanceGuard,
    logs: ServiceLogMode,
    stop: &StopSignal,
) -> Result<String, BtccError> {
    let (app_endpoint, listener, ready) = app;
    let jobs = app_endpoint.background_commands();
    let mut startup = crate::host::runtime::startup_trace::Trace::new();
    let admission::Admission {
        session_id,
        progress,
        queue,
        dispatcher,
    } = admission::prepare(&runtime, config, writer.clone(), instance, stop, jobs).await?;
    startup.phase("admission");

    let foreground_lease = capture_foreground_lease(instance)?;
    let readiness = support::publish_readiness(config).await?;
    let gateway = Arc::new(AppGatewayLifecycle::new(
        runtime.clone(),
        config,
        queue.clone(),
        writer,
        readiness.clone(),
        app_endpoint.clone(),
        instance.nonce().to_owned(),
    ));
    startup.phase("executor_publication");
    if let Err(error) = start_app_gateway(&gateway, config, &app_endpoint, logs, listener).await {
        let _ = dispatcher.close().await;
        let _ = gateway.close().await;
        return Err(error);
    }
    startup.phase("app_gateway");
    let control = start_control(&gateway, &runtime, config, instance, &dispatcher, stop).await?;
    if let Err(error) = start_runtime(&runtime, instance, &app_endpoint, stop).await {
        let _ = control.close().await;
        let _ = dispatcher.close().await;
        let _ = gateway.close().await;
        return Err(error);
    }
    startup.phase("dispatch_recovery_and_instance_ready");
    log_effective_model(&gateway, logs).await?;
    finish_startup(&config.data_root, ready, stop, queue.clone(), &runtime);
    let result = storage_health::while_serving(
        &config.data_root,
        poll_service(
            PollOwners {
                dispatcher: &dispatcher,
                queue: queue.clone(),
                progress: progress.clone(),
                config,
                subsessions: &runtime.subsessions,
                app_endpoint: &app_endpoint,
                readiness: &readiness,
                logs,
            },
            PollShutdown {
                stop,
                foreground_lease,
            },
        ),
    )
    .await;
    let close = close_serving(control, &gateway, &dispatcher, &progress).await;
    admission::cancel_reset_queue(&runtime, &queue).await?;
    result.and(close).map(|()| session_id)
}

/// Signal readiness before starting output recovery and settled record cleanup.
fn finish_startup(
    data: &std::path::Path,
    ready: tokio::sync::oneshot::Sender<()>,
    stop: &StopSignal,
    queue: Arc<butler_gateway::gateway::InboundQueue>,
    runtime: &AgentRuntime,
) {
    let _ = ready.send(());
    super::model_catalog_refresh::start(
        runtime.models.configuration.clone(),
        data.to_path_buf(),
        stop.cancellation().clone(),
    );
    let outputs = butler_runtime::outputs::OutputStore::new(data);
    let stop = stop.cancellation().clone();
    let output_stop = stop.clone();
    tokio::task::spawn_blocking(move || {
        if let Err(error) = outputs.backfill_blobs(&output_stop) {
            butler_core::diagnostic!("[outputs] output blob backfill failed: {error}");
        }
    });
    tokio::task::spawn_blocking(move || {
        if let Err(error) = queue.prune_terminal(&stop) {
            butler_core::diagnostic!("[inbound] settled record cleanup failed: {error}");
        }
    });
}

/// Recover durable dispatches before publishing the ready instance.
async fn start_runtime(
    runtime: &AgentRuntime,
    instance: &mut crate::host::service::instance::InstanceGuard,
    app_endpoint: &ActiveAppEndpoint,
    stop: &StopSignal,
) -> Result<(), BtccError> {
    stop.check_startup()?;
    runtime.context_maintenance.start();
    runtime.subsessions.recover_dispatches().await?;
    stop.check_startup()?;
    mark_ready(instance, app_endpoint, runtime, stop).await
}

fn capture_foreground_lease(
    instance: &crate::host::service::instance::InstanceGuard,
) -> Result<Option<ForegroundLease>, BtccError> {
    if instance.app_supervised() {
        ForegroundLease::capture().map(Some).map_err(io)
    } else {
        Ok(None)
    }
}

/// Rolls back the App and dispatcher if the private control plane cannot start.
async fn start_control(
    gateway: &Arc<AppGatewayLifecycle>,
    runtime: &AgentRuntime,
    config: &ServiceConfiguration,
    instance: &mut crate::host::service::instance::InstanceGuard,
    dispatcher: &IngressDispatcher,
    stop: &StopSignal,
) -> Result<GatewayControlServer, BtccError> {
    let control = match GatewayControlServer::bind(
        config.data_root.clone(),
        config.installation.clone(),
        instance.nonce().to_owned(),
        control_owners(gateway, runtime, stop),
        config
            .app
            .remote_socket()
            .map(|socket| socket.path.as_path()),
    )
    .await
    {
        Ok(control) => control,
        Err(message) => {
            let _ = dispatcher.close().await;
            let _ = gateway.close().await;
            return Err(failure("gateway_control_unavailable", message.to_string()));
        }
    };
    instance.publish_control(control.endpoint().to_owned(), control.token().to_owned());
    Ok(control)
}

/// What the control endpoint serves: the App gateway lifecycle, the restart
/// journal and this service's stop (`service_stop`).
fn control_owners(
    gateway: &Arc<AppGatewayLifecycle>,
    runtime: &AgentRuntime,
    stop: &StopSignal,
) -> ControlOwners {
    let stop = stop.clone();
    ControlOwners {
        lifecycle: gateway.clone(),
        effects: runtime.restart_effect_journal.clone(),
        stop: Arc::new(move || stop.request_controlled()),
    }
}

/// Publishes the ready record, unless a stop was requested during startup:
/// a process asked to stop never becomes ready (and never clears the stop
/// intent the next instance clears).
async fn mark_ready(
    instance: &mut crate::host::service::instance::InstanceGuard,
    app_endpoint: &ActiveAppEndpoint,
    runtime: &AgentRuntime,
    stop: &StopSignal,
) -> Result<(), BtccError> {
    if stop.requested() {
        return Err(StopSignal::cancelled_startup());
    }
    let active = app_endpoint.snapshot();
    instance
        .mark_ready(
            active.is_some(),
            active.as_ref().and_then(|active| active.base_url.clone()),
            active
                .as_ref()
                .is_some_and(|active| active.local_auth.required),
            SystemIdentity.now_iso(),
        )
        .await
        .map_err(|message| {
            // A controller marked the record `stopping` first.
            let code = if message.message() == START_CANCELLED {
                START_CANCELLED
            } else {
                "native_service_instance_state_unavailable"
            };
            failure(code, message.to_string()).with_source(message)
        })?;
    // A restart the service asked of its login job leaves no helper to
    // report: this instance coming up is the outcome.
    let _ = runtime
        .restart_effect_journal
        .finish_spawned_restart_handoffs()
        .await;
    Ok(())
}

async fn recover_inbound_queue(
    queue: Arc<butler_gateway::gateway::InboundQueue>,
) -> Result<(), BtccError> {
    tokio::task::spawn_blocking(move || {
        // A leftover claim would hide its interrupted failure from the second recovery.
        queue.recover_stale_processing_except(&HashSet::new())?;
        queue.recover_runtime_interruptions()
    })
    .await
    .map_err(|error| failure("inbound_queue_worker_failed", error.to_string()))?
    .map_err(|error| failure(error.code(), error.message()))?;
    Ok(())
}

async fn log_effective_model(
    gateway: &AppGatewayLifecycle,
    logs: ServiceLogMode,
) -> Result<(), BtccError> {
    let model = gateway.effective_default_model().await?;
    let provider = butler_models::models::parse_model_ref(&model).provider_id;
    logs.write(&format!(
        "[native-butler] ready model={model} provider={provider}"
    ));
    Ok(())
}
