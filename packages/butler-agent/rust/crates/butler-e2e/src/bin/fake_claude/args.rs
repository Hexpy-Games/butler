//! The launch flags the fake claude reads.

use serde_json::Value;

use super::FakeClaudeError;

#[derive(Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent CLI flags and settings"
)]
pub(super) struct CliArgs {
    pub mcp_url: Option<String>,
    pub mcp_auth: Option<String>,
    pub hook_url: Option<String>,
    pub hook_auth: Option<String>,
    pub resume: Option<String>,
    pub fork: bool,
    pub setting_sources: Option<String>,
    pub on_failure: Option<String>,
    pub tools: Option<String>,
    pub mcp_timeout: Option<u64>,
    pub always_load: bool,
    pub permission_prompt_tool: bool,
    pub settings_env: Value,
    pub partial_messages: bool,
    pub thinking_summaries: bool,
}

pub(super) fn parse_args(token: &str) -> Result<CliArgs, FakeClaudeError> {
    let mut parsed = CliArgs::default();
    let mut iter = std::env::args().skip(1);
    while let Some(flag) = iter.next() {
        match flag.as_str() {
            "--mcp-config" => {
                if let Some(raw) = iter.next() {
                    let config: Value = serde_json::from_str(&raw)?;
                    let butler = &config["mcpServers"]["butler"];
                    parsed.mcp_url = butler["url"].as_str().map(str::to_owned);
                    parsed.mcp_timeout = butler["timeout"].as_u64();
                    parsed.always_load = butler["alwaysLoad"] == true;
                    parsed.mcp_auth = butler["headers"]["Authorization"]
                        .as_str()
                        .map(|value| value.replace("${BUTLER_TURN_TOKEN}", token));
                }
            }
            "--settings" => {
                if let Some(raw) = iter.next() {
                    let settings: Value = serde_json::from_str(&raw)?;
                    parsed.settings_env = settings["env"].clone();
                    parsed.thinking_summaries = settings["showThinkingSummaries"] == true;
                    let hook = settings.pointer("/hooks/PreToolUse/0/hooks/0");
                    parsed.hook_url = hook.and_then(|e| e["url"].as_str()).map(str::to_owned);
                    parsed.on_failure = hook
                        .and_then(|e| e["onFailure"].as_str())
                        .map(str::to_owned);
                    parsed.hook_auth = hook
                        .and_then(|e| e["headers"]["Authorization"].as_str())
                        .map(|value| value.replace("$BUTLER_TURN_TOKEN", token));
                }
            }
            "--include-partial-messages" => parsed.partial_messages = true,
            "--resume" => parsed.resume = iter.next(),
            "--fork-session" => parsed.fork = true,
            "--tools" => parsed.tools = iter.next(),
            "--permission-prompt-tool" => parsed.permission_prompt_tool = true,
            "--setting-sources" => parsed.setting_sources = iter.next(),
            _ => {}
        }
    }
    Ok(parsed)
}
