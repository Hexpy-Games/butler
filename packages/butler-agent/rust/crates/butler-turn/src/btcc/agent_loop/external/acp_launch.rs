//! Session configuration, agent definition files, and ACP payload helpers for Antigravity.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::btcc::BtccError;

use super::shared::sanitize_session_segment;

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

pub(super) fn select_permission_option(params: Option<&Value>) -> String {
    let allow = params.is_some_and(is_butler_mcp_tool);
    let wanted_id = if allow { "allow" } else { "deny" };
    let wanted_kind = if allow { "allow_once" } else { "reject_once" };
    params
        .and_then(|value| value["options"].as_array())
        .and_then(|options| {
            options
                .iter()
                .find(|option| {
                    option["optionId"].as_str() == Some(wanted_id)
                        || option["kind"].as_str() == Some(wanted_kind)
                })
                .and_then(|option| option["optionId"].as_str())
        })
        .unwrap_or(wanted_id)
        .to_owned()
}

fn is_butler_mcp_tool(params: &Value) -> bool {
    params
        .get("toolCall")
        .and_then(|call| call["name"].as_str())
        .is_some_and(|name| name.starts_with("mcp_butler_"))
}
