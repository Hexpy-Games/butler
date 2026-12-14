//! `run_command` with `background: true`: the command starts exactly as it
//! would in the foreground, and the caller holds its job instead of waiting.
use super::{
    CommandExecution, CommandScope, GuidedCommand, active_root, command_admitted, error,
    not_admitted, observation_input, registered_access,
};
use butler_core::json::JsonDocument;
use butler_runtime::background_commands::{BackgroundCommands, StartError};
use butler_turn::btcc::BtccError;
use butler_turn::workspace::GuidedCommandInput;
use serde_json::{Map, Value, json};
use std::sync::Arc;

pub(super) fn requested(args: &Map<String, Value>) -> bool {
    args.get("background").and_then(Value::as_bool) == Some(true)
}

/// A read-only or validation command started as a job, under the same
/// admission and sandbox as its foreground run.
pub(super) async fn observation(
    owner: &GuidedCommand,
    args: &Map<String, Value>,
    scope: &CommandScope<'_>,
) -> Result<JsonDocument, BtccError> {
    let registered = scope.execution == CommandExecution::Registered;
    if registered && !command_admitted(scope) {
        return not_admitted();
    }
    let root = active_root(scope)?;
    let command = args
        .get("command")
        .and_then(Value::as_str)
        .filter(|command| !butler_core::public_text::trim_js_whitespace(command).is_empty())
        .ok_or_else(|| error("command_invalid"))?;
    if registered && let Some(rejected) = owner.check_paths(args, scope).await? {
        return Ok(rejected);
    }
    let cwd = args.get("cwd").and_then(Value::as_str).map(str::to_owned);
    let timeout_ms = args.get("timeout_ms").and_then(Value::as_f64);
    let mut input = observation_input(
        scope,
        root,
        command,
        cwd,
        timeout_ms,
        &owner.host_environment,
    );
    if registered {
        input.access = registered_access(scope);
    }
    start(owner, input, args, scope.background.as_ref()).await
}

/// Starts the job in its conversation and returns `{job_id, pid, port?, log,
/// cursor, exited, exit_code?}` after its first-output window.
pub(super) async fn start(
    owner: &GuidedCommand,
    mut input: GuidedCommandInput,
    args: &Map<String, Value>,
    background: Option<&(String, String, Arc<BackgroundCommands>)>,
) -> Result<JsonDocument, BtccError> {
    let background = background.filter(|_| !butler_models::models::sealed::is_enabled());
    let Some((session, agent, jobs)) = background else {
        return encoded(&json!({"status":"not_dispatched","reason":"background_unavailable"}));
    };
    input.background = true;
    let port = args
        .get("port")
        .and_then(Value::as_u64)
        .and_then(|port| u16::try_from(port).ok());
    let command = input.command.clone();
    let started = jobs
        .start(
            (session, agent),
            &command,
            port,
            owner.commands.start_background(input),
        )
        .await;
    match started {
        Ok(value) => encoded(&value),
        Err(StartError::Refused(reason)) => {
            encoded(&json!({"status":"not_dispatched","reason":reason}))
        }
        Err(StartError::Spawn(failure)) => Err(BtccError::from(failure)),
    }
}

fn encoded(value: &Value) -> Result<JsonDocument, BtccError> {
    JsonDocument::from_value(value)
        .map_err(|source| error("command_result_encoding_failed").with_source(source))
}
