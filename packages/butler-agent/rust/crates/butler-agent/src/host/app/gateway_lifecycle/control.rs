//! Private control protocol for the logical App lifecycle.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    task::JoinHandle,
    time::timeout,
};
use tokio_util::sync::CancellationToken;

use crate::host::ResolvedInstallation;
use crate::host::service::instance::{
    Ownership, observe, process_matches, stop_announced_for, validate_write_destinations,
};
use butler_turn::btcc::StorageEffectJournal;

use super::{AppGatewayLifecycle, GatewayControlCommand};

mod accept;
mod transport;

use transport::{read_frame, write_frame};
#[cfg(feature = "e2e-fixtures")]
mod shutdown_order;

const CONTROL_SCHEMA: &str = "butler.native-app-gateway-control.v1";
const MAX_FRAME_BYTES: usize = 8 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(3);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(90);

/// Requests this service's stop, as a stop request from the host does (see
/// the service's `StopSignal`).
pub(crate) type ServiceStopRequester = Arc<dyn Fn() + Send + Sync>;

pub(crate) struct GatewayControlServer {
    endpoint: String,
    socket: Option<PathBuf>,
    token: String,
    shutdown: CancellationToken,
    task: Option<JoinHandle<()>>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct ControlRequest {
    schema: String,
    nonce: String,
    token: String,
    command: GatewayControlCommand,
    #[serde(default)]
    intent_id: Option<String>,
    #[serde(default)]
    outcome: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct ControlResponse {
    schema: String,
    result: Value,
}

/// What the control server answers for: this instance and its owners.
struct ControlContext {
    data_root: std::path::PathBuf,
    installation: ResolvedInstallation,
    nonce: String,
    token: String,
    lifecycle: Arc<AppGatewayLifecycle>,
    effects: Arc<StorageEffectJournal>,
    stop: ServiceStopRequester,
}

/// The owners the control server needs besides its instance identity.
pub(crate) struct ControlOwners {
    pub(crate) lifecycle: Arc<AppGatewayLifecycle>,
    pub(crate) effects: Arc<StorageEffectJournal>,
    pub(crate) stop: ServiceStopRequester,
}

impl GatewayControlServer {
    pub(crate) async fn bind(
        data_root: std::path::PathBuf,
        installation: ResolvedInstallation,
        nonce: String,
        owners: ControlOwners,
        remote_socket: Option<&Path>,
    ) -> Result<Self, crate::host::HostError> {
        let socket = remote_socket.map(|_| data_root.join("remote/control.sock"));
        let (listener, endpoint) = transport::Listener::bind(socket.as_deref()).await?;
        let token = uuid::Uuid::new_v4().to_string();
        let shutdown = CancellationToken::new();
        let context = Arc::new(ControlContext {
            data_root,
            installation,
            nonce,
            token: token.clone(),
            lifecycle: owners.lifecycle,
            effects: owners.effects,
            stop: owners.stop,
        });
        let task = tokio::spawn(listener.serve(context, shutdown.clone()));
        Ok(Self {
            endpoint,
            socket,
            token,
            shutdown,
            task: Some(task),
        })
    }

    pub(crate) fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub(crate) fn token(&self) -> &str {
        &self.token
    }

    pub(crate) fn stop_accepting(&self) {
        crate::host::service::shutdown_trace::event("control_cancel_requested");
        self.shutdown.cancel();
    }

    pub(crate) async fn close(mut self) -> Result<(), crate::host::HostError> {
        self.shutdown.cancel();
        let mut task = self
            .task
            .take()
            .ok_or_else(|| "gateway_control_task_missing".to_owned())?;
        // The accept owner cancels and joins every connection before releasing
        // its context. Abort remains a fallback if that owner cannot finish.
        let result = match timeout(IO_TIMEOUT, &mut task).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(source)) if source.is_cancelled() => Ok(()),
            Ok(Err(source)) => {
                Err(crate::host::HostError::new("gateway_control_task_failed").with_source(source))
            }
            Err(source) => {
                task.abort();
                let _ = task.await;
                crate::host::service::shutdown_trace::event("control_join_timeout");
                Err(
                    crate::host::HostError::new("gateway_control_shutdown_timeout")
                        .with_source(source),
                )
            }
        };
        if let Some(socket) = self.socket {
            let removed = tokio::fs::remove_file(socket).await;
            result?;
            match removed {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                result => result,
            }
            .map_err(crate::host::HostError::from_error)
        } else {
            result
        }
    }
}

async fn serve_one(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    context: &Arc<ControlContext>,
) -> Result<(), crate::host::HostError> {
    let read = read_frame::<ControlRequest>(stream);
    #[cfg(feature = "e2e-fixtures")]
    let read = shutdown_order::read_started(&context.data_root, read);
    let request = timeout(IO_TIMEOUT, read).await.map_err(|source| {
        crate::host::service::shutdown_trace::event("control_request_timeout");
        crate::host::HostError::new("gateway_control_request_timeout").with_source(source)
    })??;
    let validation_request = request.clone();
    let validation_context = Arc::clone(context);
    let valid = tokio::task::spawn_blocking(move || {
        request_is_valid(&validation_request, &validation_context)
    })
    .await
    .unwrap_or(false);
    let result = if valid {
        run(&request, context).await
    } else {
        json!({"ok":false,"error":{"code":"gateway_control_identity_invalid","message":"Gateway control identity could not be verified"}})
    };
    timeout(
        IO_TIMEOUT,
        write_frame(
            stream,
            &ControlResponse {
                schema: CONTROL_SCHEMA.to_owned(),
                result,
            },
        ),
    )
    .await
    .map_err(|source| {
        crate::host::HostError::new("gateway_control_response_timeout").with_source(source)
    })?
}

/// The request names this instance with its token, and the instance still
/// owns DATA as its record says.
fn request_is_valid(request: &ControlRequest, context: &ControlContext) -> bool {
    request.schema == CONTROL_SCHEMA
        && request.nonce == context.nonce
        && constant_time_equal(request.token.as_bytes(), context.token.as_bytes())
        && validate_write_destinations(&context.data_root, &context.installation).is_ok()
        && observe(&context.data_root).is_ok_and(|Ownership { locked, record }| {
            locked
                && record.is_some_and(|record| {
                    state_admits(request.command, &record.state)
                        && record.nonce == context.nonce
                        && record.control_token.as_deref().is_some_and(|stored| {
                            constant_time_equal(stored.as_bytes(), context.token.as_bytes())
                        })
                        && process_matches(&record).unwrap_or(false)
                })
        })
}

/// Commands run while the instance is ready; a stopping instance (its
/// controller marked the record first) still takes its stop and reports a
/// restart handoff.
fn state_admits(command: GatewayControlCommand, state: &str) -> bool {
    state == "ready"
        || (state == "stopping"
            && matches!(
                command,
                GatewayControlCommand::RestartHandoffResult | GatewayControlCommand::ServiceStop
            ))
}

async fn run(request: &ControlRequest, context: &ControlContext) -> Value {
    let command = async {
        match request.command {
            GatewayControlCommand::RestartHandoffResult => {
                record_restart_handoff(request, &context.effects).await
            }
            GatewayControlCommand::ServiceStop => stop_service(request, context),
            command => context.lifecycle.execute(command).await,
        }
    };
    match timeout(COMMAND_TIMEOUT, command).await {
        Err(_) => {
            json!({"ok":false,"error":{"code":"gateway_lifecycle_timeout","message":"Gateway lifecycle command timed out"}})
        }
        Ok(Ok(data)) => json!({"ok":true,"data":data}),
        Ok(Err(message)) => {
            let (code, message) = lifecycle_error_parts(message.message());
            json!({"ok":false,"error":{"code":code,"message":message}})
        }
    }
}

async fn record_restart_handoff(
    request: &ControlRequest,
    effects: &StorageEffectJournal,
) -> Result<Value, crate::host::HostError> {
    let key = request
        .intent_id
        .as_deref()
        .ok_or("restart_handoff_result_invalid")?;
    let state = restart_outcome(request.outcome.as_deref())?;
    effects
        .finish_restart_handoff(key.to_owned(), state)
        .await
        .map_err(|error| format!("{}: journal result could not be recorded", error.code()))?;
    Ok(json!({"recorded":true}))
}

/// `service_stop`: the controller's stop of this instance, delivered where
/// the host has no stop signal (Windows). As with SIGTERM, the controller
/// announced the stop in the DATA stop intent first; the intent id is the
/// instance nonce the intent names.
fn stop_service(
    request: &ControlRequest,
    context: &ControlContext,
) -> Result<Value, crate::host::HostError> {
    let announced = request.intent_id.as_deref() == Some(context.nonce.as_str())
        && stop_announced_for(
            &context.data_root,
            butler_platform::package_host::host_pid(),
            &context.nonce,
        );
    if !announced {
        return Err("service_stop_unannounced: no stop intent names this instance".into());
    }
    (context.stop)();
    Ok(json!({"stopping":true}))
}

fn restart_outcome(value: Option<&str>) -> Result<&'static str, crate::host::HostError> {
    match value {
        Some("ready") => Ok("ready"),
        Some("target_gone") => Ok("target_gone"),
        Some("target_changed") => Ok("target_changed"),
        Some("stop_failed") => Ok("stop_failed"),
        Some("start_failed") => Ok("start_failed"),
        Some("start_unverified") => Ok("start_unverified"),
        Some("precondition_failed") => Ok("precondition_failed"),
        _ => Err("restart_handoff_result_invalid".into()),
    }
}

pub(crate) async fn report_restart_handoff(
    data_root: &Path,
    record: &crate::host::service::instance::InstanceRecord,
    key: &str,
    outcome: &str,
) -> Result<(), crate::host::HostError> {
    restart_outcome(Some(outcome))?;
    let request = json!({
        "schema":CONTROL_SCHEMA,"nonce":record.nonce,"command":"restart_handoff_result",
        "intent_id":key,"outcome":outcome,
    });
    send(data_root, record, request, "restart_handoff_result_failed")
        .await
        .map(|_| ())
}

/// Sends `service_stop` to the instance `record` names, after the caller
/// announced the stop in the DATA stop intent (see [`stop_service`]).
pub(crate) async fn request_service_stop(
    data_root: &Path,
    record: &crate::host::service::instance::InstanceRecord,
) -> Result<(), crate::host::HostError> {
    let request = json!({
        "schema":CONTROL_SCHEMA,"nonce":record.nonce,"command":"service_stop",
        "intent_id":record.nonce,
    });
    send(data_root, record, request, "service_stop_failed")
        .await
        .map(|_| ())
}

pub(crate) async fn memory_status(
    data_root: &Path,
    record: &crate::host::service::instance::InstanceRecord,
) -> Result<Value, crate::host::HostError> {
    let response = send(
        data_root,
        record,
        json!({"schema":CONTROL_SCHEMA, "nonce":record.nonce, "command":"status"}),
        "memory_status_unavailable",
    )
    .await?;
    Ok(response["data"]["memoryModel"].clone())
}

/// Sends `request` (without its token, which comes from `record`) to the
/// control endpoint `record` publishes; a refused command is its
/// error code, or `failed`.
async fn send(
    data_root: &Path,
    record: &crate::host::service::instance::InstanceRecord,
    mut request: Value,
    failed: &str,
) -> Result<Value, crate::host::HostError> {
    let endpoint = record
        .control_endpoint
        .as_deref()
        .ok_or("gateway_control_unavailable")?;
    let target = transport::Target::parse(endpoint, data_root)?;
    request["token"] = Value::from(
        record
            .control_token
            .as_deref()
            .ok_or("gateway_control_unavailable")?,
    );
    let mut stream = target.connect().await?;
    timeout(IO_TIMEOUT, write_frame(&mut stream, &request))
        .await
        .map_err(|source| {
            crate::host::HostError::new("gateway_control_timeout").with_source(source)
        })??;
    let response: ControlResponse = timeout(IO_TIMEOUT, read_frame(&mut stream))
        .await
        .map_err(|source| {
            crate::host::HostError::new("gateway_control_timeout").with_source(source)
        })??;
    if response.schema != CONTROL_SCHEMA || response.result["ok"] != true {
        return Err(response.result["error"]["code"]
            .as_str()
            .unwrap_or(failed)
            .to_owned()
            .into());
    }
    Ok(response.result)
}

fn lifecycle_error_parts(message: &str) -> (&str, &str) {
    message
        .split_once(": ")
        .filter(|(code, _)| {
            !code.is_empty()
                && code
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        })
        .unwrap_or(("gateway_lifecycle_failed", message))
}

fn constant_time_equal(left: &[u8], right: &[u8]) -> bool {
    let mut difference = left.len() ^ right.len();
    let length = left.len().max(right.len());
    for index in 0..length {
        difference |= usize::from(
            left.get(index).copied().unwrap_or(0) ^ right.get(index).copied().unwrap_or(0),
        );
    }
    difference == 0
}
