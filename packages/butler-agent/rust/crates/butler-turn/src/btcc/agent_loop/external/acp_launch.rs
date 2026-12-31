//! Session configuration, agent definition files, and ACP payload helpers for Antigravity.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::btcc::BtccError;

use super::shared::{
    ExternalContext, is_butler_tool, printable_tool_name, sanitize_session_segment,
};

/// What agy puts before the name of a tool on Butler's MCP server.
const BUTLER_PREFIX: &str = "mcp_butler_";

pub(super) struct AcpSessionConfig {
    pub cwd: String,
    pub turn_id: String,
    pub token: String,
    pub gateway_base_url: String,
    pub model_id: String,
    pub stored_session_id: Option<String>,
}

pub(super) async fn write_agent_definition(
    data_root: &Path,
    session_id: &str,
    instructions: Option<&str>,
) -> Result<PathBuf, BtccError> {
    let folder = sanitize_session_segment(session_id);
    let session_dir = data_root.join("external").join("agy").join(folder);
    let agents_dir = session_dir.join(".agents").join("agents");
    tokio::fs::create_dir_all(&agents_dir)
        .await
        .map_err(|error| BtccError::relay("external_agent_dir_failed", error.to_string(), error))?;
    let body = instructions.unwrap_or_default();
    let markdown = format!("---\nname: butler\ndescription: Butler\ntools: []\n---\n\n{body}\n");
    tokio::fs::write(agents_dir.join("butler.md"), markdown)
        .await
        .map_err(|error| {
            BtccError::relay(
                "external_agent_prompt_write_failed",
                error.to_string(),
                error,
            )
        })?;
    Ok(session_dir)
}

pub(super) fn mcp_servers_value(config: &AcpSessionConfig) -> Value {
    let base = config.gateway_base_url.trim_end_matches('/');
    json!([{
        "type": "http",
        "name": "butler",
        "url": format!("{base}/mcp/turn/{}", config.turn_id),
        "headers": [{ "name": "Authorization", "value": format!("Bearer {}", config.token) }]
    }])
}

/// The answer to a permission request: allowed once for an offered Butler
/// tool, else rejected; cancelled when the agent offers no such option.
pub(super) fn permission_outcome(params: Option<&Value>, tool_names: &[String]) -> Value {
    let allow = params
        .and_then(|value| value.pointer("/toolCall/name")?.as_str())
        .is_some_and(|name| is_butler_tool(name, BUTLER_PREFIX, tool_names));
    let (wanted_id, wanted_kind) = if allow {
        ("allow", "allow_once")
    } else {
        ("deny", "reject_once")
    };
    params
        .and_then(|value| value["options"].as_array())
        .into_iter()
        .flatten()
        .find(|option| {
            option["optionId"].as_str() == Some(wanted_id)
                || option["kind"].as_str() == Some(wanted_kind)
        })
        .and_then(|option| option["optionId"].as_str())
        .map_or_else(
            || json!({ "outcome": "cancelled" }),
            |id| json!({ "outcome": "selected", "optionId": id }),
        )
}

/// What a `session/update` says about a tool the agent runs.
pub(super) enum ToolReport {
    Foreign(String),
    Unnamed,
    Nothing,
}

/// Judges a tool report by its name, which the agent may send late or never.
pub(super) fn tool_report(params: &Value, tool_names: &[String]) -> ToolReport {
    let update = &params["update"];
    let kind = update["sessionUpdate"].as_str();
    if !matches!(kind, Some("tool_call" | "tool_call_update")) {
        return ToolReport::Nothing;
    }
    match update["name"].as_str() {
        Some(name) if is_butler_tool(name, BUTLER_PREFIX, tool_names) => ToolReport::Nothing,
        Some(name) => ToolReport::Foreign(printable_tool_name(name)),
        None if kind == Some("tool_call") => ToolReport::Unnamed,
        None => ToolReport::Nothing,
    }
}

pub(super) async fn observe_acp_update<H>(params: &Value, context: &mut ExternalContext<'_, H>) {
    let update = &params["update"];
    let Some(delta) = update
        .pointer("/content/text")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
    else {
        return;
    };
    match update["sessionUpdate"].as_str() {
        Some("agent_message_chunk") => {
            context
                .stream
                .save_thinking(context.progress, context.model_ref)
                .await;
            context.stream.text(delta);
        }
        Some("agent_thought_chunk") => context.stream.thinking(delta),
        _ => {}
    }
}
