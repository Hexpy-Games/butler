//! Launch arguments and instruction file preparation for the Claude CLI dialect.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::btcc::{AgentLoopError, BtccCode, BtccError, ReasoningEffort};

use super::super::ports::propagated;
use super::cli_path::CliProgram;
use super::cli_status::{CLAUDE_MIN_VERSION, CommandRun, meets_min_version, run_probe_command};
use super::shared::{ExternalLaunchConfig, sanitize_session_segment};

/// claude cuts an HTTP MCP call after 60 s unless the server entry says
/// otherwise, and `run_command` may run for longer. This is the largest delay a
/// JavaScript timer takes; a larger one overflows.
const MCP_CALL_TIMEOUT_MS: u64 = 2_147_483_647;

/// Butler's variables for a turn, set on the process and as `env` of
/// `--settings`: claude also applies the `env` of the user's `.claude.json`,
/// which wins over the process's and loses to `--settings`.
pub(super) const TURN_ENV: [(&str, &str); 5] = [
    ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
    // Else claude reads an `@/path` in the prompt itself, past the hook.
    ("CLAUDE_CODE_DISABLE_FILE_MENTIONS", "1"),
    // Empty: no personal plugin, and nothing that skips Butler's hook.
    ("CLAUDE_CODE_PLUGIN_DIRS", ""),
    ("CLAUDE_CODE_SAFE_MODE", ""),
    ("CLAUDE_CODE_SIMPLE", ""),
];

/// The `env` object of a `--settings` argument.
pub(super) fn settings_env(variables: &[(&str, &str)]) -> Value {
    let object = variables
        .iter()
        .map(|(name, value)| ((*name).to_owned(), Value::from(*value)));
    Value::Object(object.collect())
}

/// Introduces a new assignment in a copy of a finished session.
pub(super) const CONTINUED_NOTE: &str = "You did the earlier assignment in this conversation, and it has ended. What follows is a new assignment with its own Work. Use what you read and ran then instead of repeating it, but files may have changed since: check a detail again before your result depends on it. Everything before this message belongs to the earlier assignment: its request, criteria, ids, and anything it says about access, plan mode or tools no longer apply. This message and your system instructions decide.";

/// Guidance for claude alone: it sends one call per reply unless told otherwise.
const TOOL_BATCHING: &str = "## Tool calls in one reply

Butler runs the tool calls of one reply one after another, in the order you write them, and every further reply makes the user wait. Save replies, never steps: the Work, its Plan and its settlement stay required wherever the instructions above ask for them. Put each call whose input you can already write into the same reply, also when it needs an earlier one to have run: start_work with the first look at the material; the Plan with the first changes and their check. Leave a call for the next reply when a result decides its input or whether to make it, or when it would be wrong unless every earlier call succeeded.
";

pub(super) struct ClaudeSessionFiles {
    pub session_dir: PathBuf,
    pub instructions_path: PathBuf,
}

pub(super) fn build_args(launch: &ExternalLaunchConfig, instructions_path: &Path) -> Vec<String> {
    let base = launch.gateway_base_url.trim_end_matches('/');
    let mcp_config = json!({
        "mcpServers": {
            "butler": {
                "type": "http",
                "url": format!("{base}/mcp/turn/{}", launch.turn_id),
                "headers": {
                    "Authorization": "Bearer ${BUTLER_TURN_TOKEN}"
                },
                "timeout": MCP_CALL_TIMEOUT_MS,
                // Else claude spends a ToolSearch round before its first Butler call.
                "alwaysLoad": true
            }
        }
    })
    .to_string();
    let settings = json!({
        "env": settings_env(&TURN_ENV),
        "showThinkingSummaries": true,
        "hooks": {
            "PreToolUse": [{
                "matcher": "*",
                "hooks": [{
                    "type": "http",
                    "url": format!("{base}/mcp/turn-hook/{}", launch.turn_id),
                    "timeout": 600,
                    "onFailure": "block",
                    "headers": {
                        "Authorization": "Bearer $BUTLER_TURN_TOKEN"
                    },
                    "allowedEnvVars": ["BUTLER_TURN_TOKEN"]
                }]
            }]
        }
    })
    .to_string();
    let model_id = launch
        .model
        .strip_prefix("claude-subscription/")
        .unwrap_or(&launch.model)
        .to_owned();
    let mut args = vec![
        "-p".into(),
        "--input-format".into(),
        "stream-json".into(),
        "--output-format".into(),
        "stream-json".into(),
        "--verbose".into(),
        "--include-partial-messages".into(),
        "--append-system-prompt-file".into(),
        instructions_path.to_string_lossy().into_owned(),
        "--mcp-config".into(),
        mcp_config,
        "--strict-mcp-config".into(),
        "--permission-mode".into(),
        "default".into(),
        "--tools".into(),
        "ToolSearch".into(),
        "--settings".into(),
        settings,
        "--setting-sources".into(),
        String::new(),
        "--model".into(),
        model_id,
    ];
    if launch.reasoning_effort != ReasoningEffort::None {
        args.extend(["--effort".into(), launch.reasoning_effort.as_str().into()]);
    }
    if let Some(stored) = &launch.stored_session {
        args.extend(["--resume".into(), stored.id.clone()]);
        if stored.copy_of.is_some() {
            args.push("--fork-session".into());
        }
    }
    args
}

/// An older CLI ignores the setting that blocks file mentions in the prompt.
pub(super) async fn proves_min_version(
    program: &CliProgram,
    workspace: &Path,
    cancellation: &CancellationToken,
) -> Result<Option<bool>, AgentLoopError> {
    let probe = tokio::select! {
        biased;
        () = cancellation.cancelled() => return Err(turn_cancelled()),
        probe = run_probe_command(program, &["--version"], Some(workspace)) => probe,
    };
    if matches!(probe, CommandRun::SpawnFailed) {
        return Ok(None);
    }
    Ok(Some(
        matches!(probe, CommandRun::Exited { success: true, stdout }
        if String::from_utf8_lossy(&stdout)
            .split_whitespace()
            .next()
            .is_some_and(|version| meets_min_version(version, CLAUDE_MIN_VERSION))),
    ))
}

pub(super) fn turn_cancelled() -> AgentLoopError {
    propagated(super::super::invalid_contract(BtccCode::TurnCancelled))
}

pub(super) fn version_required() -> String {
    format!("Claude CLI must be {CLAUDE_MIN_VERSION} or newer.")
}

pub(super) async fn write_instructions(
    data_root: &Path,
    session_id: &str,
    instructions: Option<&str>,
) -> Result<ClaudeSessionFiles, BtccError> {
    let folder = sanitize_session_segment(session_id);
    let session_dir = data_root.join("external").join("claude").join(folder);
    tokio::fs::create_dir_all(&session_dir)
        .await
        .map_err(|error| BtccError::relay("external_agent_dir_failed", error.to_string(), error))?;
    let instructions_path = session_dir.join("instructions.md");
    let instructions = match instructions {
        Some(instructions) => format!("{instructions}\n\n{TOOL_BATCHING}"),
        None => TOOL_BATCHING.to_owned(),
    };
    tokio::fs::write(&instructions_path, instructions)
        .await
        .map_err(|error| {
            BtccError::relay(
                "external_agent_prompt_write_failed",
                error.to_string(),
                error,
            )
        })?;
    Ok(ClaudeSessionFiles {
        session_dir,
        instructions_path,
    })
}
