//! Launch arguments and instruction file preparation for the Claude CLI dialect.

use std::path::{Path, PathBuf};

use serde_json::json;

use crate::btcc::{BtccError, ReasoningEffort};

use super::shared::{ExternalLaunchConfig, sanitize_session_segment};

/// claude cuts an HTTP MCP call after 60 s unless the server entry says
/// otherwise, and `run_command` may run for longer. This is the largest delay a
/// JavaScript timer takes; a larger one overflows.
const MCP_CALL_TIMEOUT_MS: u64 = 2_147_483_647;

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
                "timeout": MCP_CALL_TIMEOUT_MS
            }
        }
    })
    .to_string();
    let settings = json!({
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
    if let Some(resume_id) = &launch.stored_session_id {
        args.push("--resume".into());
        args.push(resume_id.clone());
    }
    args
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
    tokio::fs::write(&instructions_path, instructions.unwrap_or_default())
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
