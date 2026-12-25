//! Source-shaped run_command binding over the process command and output owners.

mod artifacts;
mod background;
mod effect;
mod evidence;
mod jobs;
mod ledger_guard;
mod output;
mod path_guard;
mod registered_artifacts;
mod scope;
mod structured_stdout;
mod task_scope;
pub(in crate::host) mod timing;
mod validation;

use butler_models::models::current_computer_environment as current_env;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Map, Value};
use tokio_util::sync::CancellationToken;

use butler_core::json::JsonDocument;
use butler_runtime::background_commands::{BackgroundCommands, WakeRequest};
use butler_runtime::context::ToolOutput;
use butler_turn::btcc::{BtccError, TargetScope};
use butler_turn::workspace::{
    Commands, GuidedAccess, GuidedCommandInput, LegacyShell, StructuredCommandInput,
    WorkspaceReference,
};
use jobs::CommandJobs;

#[derive(Clone)]
pub(crate) struct GuidedCommand {
    commands: Commands,
    output: ToolOutput,
    host_environment: Arc<HashMap<String, String>>,
    jobs: CommandJobs,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommandExecution {
    Sandboxed,
    Registered,
}

#[derive(Clone)]
pub(crate) struct CommandScope<'a> {
    pub attachments: Vec<String>,
    pub target_scope: TargetScope,
    pub allowed_folders: Vec<PathBuf>,
    pub extra_write_roots: Vec<PathBuf>,
    pub protected_roots: &'a [PathBuf],
    pub workspace_reference: Option<&'a WorkspaceReference>,
    pub workspace_path: &'a Path,
    pub butler_data: &'a Path,
    pub execution: CommandExecution,
    pub contained_reads: bool,
    pub abort: CancellationToken,
    pub allowed_tools_and_effects: Option<&'a [String]>,
    pub installation_root: Option<&'a Path>,
    /// Outside Full Access, the kernel keeps secrets unreadable to commands
    /// that run with the user's access, on hosts that can.
    pub deny_secret_reads: bool,
    pub background: Option<BackgroundScope>,
}

/// The job a background command becomes: its conversation, the session that started it, the registry it joins and whether it wakes the conversation.
#[derive(Clone)]
pub(crate) struct BackgroundScope {
    pub session: String,
    pub agent: String,
    pub jobs: Arc<BackgroundCommands>,
    pub wake: Option<WakeRequest>,
}

pub(crate) struct PreparedCommandEffect {
    pub target: String,
    pub input: Value,
    pub adapter: Arc<dyn butler_turn::btcc::EffectAdapter>,
}

impl GuidedCommand {
    pub(crate) fn new(
        commands: Commands,
        output: ToolOutput,
        host_environment: Arc<HashMap<String, String>>,
    ) -> Self {
        Self {
            commands,
            output,
            host_environment,
            jobs: CommandJobs::new(),
        }
    }

    /// The host environment commands start from.
    pub(crate) fn host_environment(&self) -> Arc<HashMap<String, String>> {
        Arc::clone(&self.host_environment)
    }

    pub(crate) async fn close(&self) {
        self.jobs.close().await;
    }

    /// An observation, or with `background: true` its start as a job.
    pub(crate) async fn run_observation(
        &self,
        args: &Map<String, Value>,
        scope: CommandScope<'_>,
    ) -> Result<JsonDocument, BtccError> {
        if background::requested(args) {
            return background::observation(self, args, &scope).await;
        }
        self.execute_observation(args, scope).await
    }

    async fn execute_observation(
        &self,
        args: &Map<String, Value>,
        scope: CommandScope<'_>,
    ) -> Result<JsonDocument, BtccError> {
        let timing = timing::CommandTiming::new("observation");
        let effect = args
            .get("state_effect")
            .and_then(Value::as_str)
            .unwrap_or("read_only");
        if effect != "read_only" && effect != "validation" {
            return Err(error(if effect == "remote_observation" {
                "command_remote_observation_requires_typed_effect"
            } else {
                "command_mutation_requires_typed_effect"
            }));
        }
        let registered = scope.execution == CommandExecution::Registered;
        if registered && !command_admitted(&scope) {
            return not_admitted();
        }
        let root = active_root(&scope)?;
        let raw_command = args
            .get("command")
            .and_then(Value::as_str)
            .ok_or_else(|| error("command_invalid"))?;
        if raw_command.is_empty()
            || (registered && butler_core::public_text::trim_js_whitespace(raw_command).is_empty())
        {
            return Err(error("command_invalid"));
        }
        let command = if registered {
            butler_core::public_text::trim_js_whitespace(raw_command)
        } else {
            raw_command
        };
        let cwd = args.get("cwd").and_then(Value::as_str).map(str::to_owned);
        let timeout_ms = if registered {
            Some(registered_timeout(args.get("timeout_ms")))
        } else {
            args.get("timeout_ms").and_then(Value::as_f64)
        };
        if registered {
            timing.mark("before_cwd_job");
            let guarded_root = root.clone();
            let requested = cwd.clone();
            let resolved_cwd = self
                .jobs
                .run(move || {
                    let _timing = timing::CommandTiming::new("registered_cwd");
                    Commands::guarded_directory(&guarded_root, requested.as_deref())
                })
                .await?
                .map_err(BtccError::from)?;
            timing.mark("before_guard");
            if let Some(rejected) = self.check_paths(args, &scope).await? {
                timing.mark("refused");
                return Ok(rejected);
            }
            let before_git = registered_artifacts::snapshot(
                &self.commands,
                &root,
                Arc::clone(&self.host_environment),
                scope.abort.clone(),
            )
            .await;
            let started = std::time::SystemTime::now();
            let generated = scope.butler_data.join("artifacts/generated");
            self.jobs
                .run(move || std::fs::create_dir_all(generated))
                .await?
                .map_err(|error| {
                    BtccError::relayed("command_artifact_directory_failed", error.to_string())
                        .with_source(error)
                })?;
            let data = scope.butler_data.to_path_buf();
            let host = Arc::clone(&self.host_environment);
            let environment = self
                .jobs
                .run(move || Commands::tool_environment(&host, &data, &current_env()))
                .await?
                .map_err(BtccError::from)?;
            let output_abort = scope.abort.clone();
            let result = self
                .commands
                .submit_structured(StructuredCommandInput {
                    steps: Vec::new(),
                    cwd: Some(resolved_cwd.clone()),
                    environment: environment
                        .into_iter()
                        .map(|(key, value)| (key, Some(value)))
                        .collect(),
                    host_environment: (*self.host_environment).clone(),
                    inherit_environment: false,
                    stdin: String::new(),
                    timeout_ms,
                    abort: scope.abort.clone(),
                    legacy: Some(scope.legacy_shell(command)),
                })
                .map_err(BtccError::from)?
                .await
                .map_err(|source| error("command_completion_lost").with_source(source))?;
            return output::registered_result(
                output::OutputResources {
                    output: &self.output,
                    jobs: &self.jobs,
                },
                command.into(),
                resolved_cwd.to_string_lossy().into_owned(),
                result,
                scope.output_origin(args, &root, started),
                output::RegisteredContext {
                    before_git,
                    commands: &self.commands,
                    host_environment: Arc::clone(&self.host_environment),
                    abort: output_abort,
                },
            )
            .await;
        }
        let before = Some(self.artifact_snapshot(&scope).await?);
        let started = std::time::SystemTime::now();
        let input = observation_input(
            &scope,
            root.clone(),
            command,
            cwd,
            timeout_ms,
            &self.host_environment,
        );
        let spooled = self
            .commands
            .submit_guided(input)
            .map_err(BtccError::from)?
            .await
            .map_err(|source| error("command_completion_lost").with_source(source))?
            .map_err(BtccError::from)?;
        output::public_result(
            output::OutputResources {
                output: &self.output,
                jobs: &self.jobs,
            },
            spooled,
            scope.output_origin(args, &root, started),
            before,
            None,
        )
        .await
    }

    /// `project_write`: the access decision allowed this mutation only inside
    /// the project-write sandbox (Auto), so it runs there.
    pub(crate) async fn prepare_effect(
        &self,
        args: &Map<String, Value>,
        scope: CommandScope<'_>,
        project_write: bool,
        roots_only: bool,
    ) -> Result<PreparedCommandEffect, BtccError> {
        effect::prepare(self, args, scope, project_write, roots_only).await
    }
}

fn observation_input(
    scope: &CommandScope<'_>,
    root: PathBuf,
    command: &str,
    cwd: Option<String>,
    timeout_ms: Option<f64>,
    host_environment: &HashMap<String, String>,
) -> GuidedCommandInput {
    GuidedCommandInput {
        attachments: scope.attachments.clone(),
        allowed_folders: scope.allowed_folders.clone(),
        extra_write_roots: Vec::new(),
        extra_roots_only: false,
        protected_roots: scope.protected_roots.to_vec(),
        installation_root: scope.installation_root.map(Path::to_path_buf),
        command: command.to_owned(),
        cwd,
        workspace_root: root,
        butler_data: scope.butler_data.to_path_buf(),
        timeout_ms,
        access: observation_access(scope.contained_reads),
        host_environment: host_environment.clone(),
        computer_environment: current_env(),
        background: false,
        abort: scope.abort.clone(),
    }
}

fn active_root(scope: &CommandScope<'_>) -> Result<PathBuf, BtccError> {
    match scope.workspace_reference {
        Some(reference) => reference
            .get()
            .map_err(|error| BtccError::relayed(error.code(), error.code())),
        None => Ok(scope.workspace_path.to_path_buf()),
    }
}

fn registered_timeout(value: Option<&Value>) -> f64 {
    let Some(value) = value
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
    else {
        return 30_000.0;
    };
    value.clamp(1_000.0, 300_000.0)
}

fn error(code: &'static str) -> BtccError {
    BtccError::relayed(code, code)
}

/// The access of the registered shell: secrets unreadable outside Full Access
/// on hosts that can, otherwise the user's own.
fn registered_access(scope: &CommandScope<'_>) -> GuidedAccess {
    if scope.deny_secret_reads && butler_platform::command_sandbox::secret_reads_deniable() {
        GuidedAccess::SecretReadsDenied
    } else {
        GuidedAccess::FullAccessContained
    }
}

fn observation_access(contained: bool) -> GuidedAccess {
    if contained {
        GuidedAccess::ContainedObservation
    } else {
        GuidedAccess::ReadOnlyObservation
    }
}

fn command_admitted(scope: &CommandScope<'_>) -> bool {
    scope
        .allowed_tools_and_effects
        .is_none_or(|allowed| allowed.iter().any(|name| name == "run_command:workspace"))
}

fn not_admitted() -> Result<JsonDocument, BtccError> {
    JsonDocument::from_value(&serde_json::json!({
        "ok": false, "error": "tool_not_admitted",
        "message": "Running commands is not allowed for this task.",
        "recovery_hint": "Use only the changes this task allows."
    }))
    .map_err(|source| error("command_result_encoding_failed").with_source(source))
}

fn directory_path_form(contained: bool) -> butler_turn::workspace::PathForm {
    if contained {
        butler_turn::workspace::PathForm::Contained
    } else {
        butler_turn::workspace::PathForm::RelativeOrAbsolute
    }
}
