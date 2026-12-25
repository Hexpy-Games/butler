//! Status probing for external subscription CLIs (`claude` and `agy`).

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde_json::Value;

use super::cli_path::{CliProgram, cli_program};

const CLAUDE_ID: &str = "claude-subscription";
const CLAUDE_LABEL: &str = "Claude";
pub(super) const CLAUDE_MIN_VERSION: &str = "2.1.299";

pub(super) const AGY_ID: &str = "agy";
const AGY_LABEL: &str = "Gemini (Antigravity)";
const AGY_MIN_VERSION: &str = "1.5.28";

pub(super) const PROBE_TIMEOUT: Duration = Duration::from_secs(15);

/// Observed installation, version, and sign-in status of an external CLI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternalCliProbeStatus {
    Ready,
    SignedOut,
    UpdateRequired,
    NotInstalled,
    Unknown,
}

/// Result of probing an external subscription CLI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalCliProbe {
    pub status: ExternalCliProbeStatus,
    pub version: Option<String>,
}

/// Human-facing label for a known external CLI provider.
pub fn external_cli_label(provider_id: &str) -> Option<&'static str> {
    match provider_id {
        CLAUDE_ID => Some(CLAUDE_LABEL),
        AGY_ID => Some(AGY_LABEL),
        _ => None,
    }
}

/// Minimum supported CLI version for a known external CLI provider.
pub fn external_cli_min_version(provider_id: &str) -> Option<&'static str> {
    match provider_id {
        CLAUDE_ID => Some(CLAUDE_MIN_VERSION),
        AGY_ID => Some(AGY_MIN_VERSION),
        _ => None,
    }
}

/// Probes whether an external subscription CLI is installed, current, and signed in.
pub async fn probe_external_cli(provider_id: &str) -> ExternalCliProbe {
    match provider_id {
        CLAUDE_ID => probe_claude().await,
        AGY_ID => probe_agy().await,
        _ => ExternalCliProbe {
            status: ExternalCliProbeStatus::NotInstalled,
            version: None,
        },
    }
}

pub(super) enum CommandRun {
    SpawnFailed,
    TimedOut,
    Exited { success: bool, stdout: Vec<u8> },
}

/// Runs `program` in `folder`, or in Butler's own when there is none.
pub(super) async fn run_probe_command(
    program: &CliProgram,
    args: &[&str],
    folder: Option<&Path>,
) -> CommandRun {
    let mut command = program.command();
    if let Some(folder) = folder {
        command.current_dir(folder);
    }
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let Ok(child) = command.spawn() else {
        return CommandRun::SpawnFailed;
    };
    match tokio::time::timeout(PROBE_TIMEOUT, child.wait_with_output()).await {
        Ok(Ok(output)) => CommandRun::Exited {
            success: output.status.success(),
            stdout: output.stdout,
        },
        Ok(Err(_)) => CommandRun::SpawnFailed,
        Err(_) => CommandRun::TimedOut,
    }
}

async fn probe_version(
    program: &CliProgram,
    min_version: &str,
) -> Result<String, ExternalCliProbe> {
    match run_probe_command(program, &["--version"], None).await {
        CommandRun::SpawnFailed | CommandRun::Exited { success: false, .. } => {
            Err(ExternalCliProbe {
                status: ExternalCliProbeStatus::NotInstalled,
                version: None,
            })
        }
        CommandRun::TimedOut => Err(ExternalCliProbe {
            status: ExternalCliProbeStatus::Unknown,
            version: None,
        }),
        CommandRun::Exited {
            success: true,
            stdout,
        } => {
            let text = String::from_utf8_lossy(&stdout);
            let Some(version) = text.split_whitespace().next().map(str::to_owned) else {
                return Err(ExternalCliProbe {
                    status: ExternalCliProbeStatus::Unknown,
                    version: None,
                });
            };
            let below = matches!(
                (version_parts(&version), version_parts(min_version)),
                (Some(a), Some(b)) if a < b
            );
            if below {
                return Err(ExternalCliProbe {
                    status: ExternalCliProbeStatus::UpdateRequired,
                    version: Some(version),
                });
            }
            Ok(version)
        }
    }
}

async fn probe_claude() -> ExternalCliProbe {
    let Some(program) = cli_program(CLAUDE_ID).await else {
        return ExternalCliProbe {
            status: ExternalCliProbeStatus::NotInstalled,
            version: None,
        };
    };
    let version = match probe_version(&program, CLAUDE_MIN_VERSION).await {
        Ok(version) => version,
        Err(result) => return result,
    };
    let status = match run_probe_command(&program, &["auth", "status", "--json"], None).await {
        CommandRun::TimedOut | CommandRun::SpawnFailed => ExternalCliProbeStatus::Unknown,
        CommandRun::Exited { stdout, .. } => {
            let logged_in = serde_json::from_slice::<Value>(&stdout)
                .ok()
                .and_then(|value| value.get("loggedIn").and_then(Value::as_bool))
                .unwrap_or(false);
            if logged_in {
                ExternalCliProbeStatus::Ready
            } else {
                ExternalCliProbeStatus::SignedOut
            }
        }
    };
    ExternalCliProbe {
        status,
        version: Some(version),
    }
}

async fn probe_agy() -> ExternalCliProbe {
    let Some(program) = cli_program(AGY_ID).await else {
        return ExternalCliProbe {
            status: ExternalCliProbeStatus::NotInstalled,
            version: None,
        };
    };
    let version = match probe_version(&program, AGY_MIN_VERSION).await {
        Ok(version) => version,
        Err(result) => return result,
    };
    let status = match run_probe_command(&program, &["login", "--status"], None).await {
        CommandRun::TimedOut | CommandRun::SpawnFailed => ExternalCliProbeStatus::Unknown,
        CommandRun::Exited { success: true, .. } => ExternalCliProbeStatus::Ready,
        CommandRun::Exited { success: false, .. } => ExternalCliProbeStatus::SignedOut,
    };
    ExternalCliProbe {
        status,
        version: Some(version),
    }
}

/// Whether `version` parses and is at least `min_version`.
pub(super) fn meets_min_version(version: &str, min_version: &str) -> bool {
    matches!(
        (version_parts(version), version_parts(min_version)),
        (Some(a), Some(b)) if a >= b
    )
}

fn version_parts(v: &str) -> Option<Vec<u64>> {
    v.split('.').map(|p| p.parse().ok()).collect()
}
