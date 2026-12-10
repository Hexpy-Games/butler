//! Dialect selection and dispatch for external agent runners (`agy` and `claude-subscription`).

use crate::btcc::{AgentLoopError, BtccError};

use super::acp::AcpClient;
use super::claude::ClaudeClient;
use super::shared::{ExternalContext, ExternalLaunchConfig, ExternalToolHandler, PromptOutcome};

const AGY_NOT_FOUND_MESSAGE: &str = "Antigravity (agy) was not found.";
const CLAUDE_NOT_FOUND_MESSAGE: &str = "Claude CLI (claude) was not found.";

/// Returns the CLI binary name or override path for an external provider.
pub fn cli_binary(provider_id: &str) -> Option<String> {
    let (env_var, default) = match provider_id {
        "claude-subscription" => ("BUTLER_CLAUDE_BIN", "claude"),
        "agy" => ("BUTLER_AGY_BIN", "agy"),
        _ => return None,
    };
    Some(
        std::env::var(env_var)
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| default.to_owned()),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Dialect {
    Agy,
    Claude,
}

impl Dialect {
    pub(super) fn from_provider(provider: &str) -> Result<Self, BtccError> {
        match provider {
            "agy" => Ok(Self::Agy),
            "claude-subscription" => Ok(Self::Claude),
            other => Err(BtccError::relayed(
                "external_agent_provider_unsupported",
                format!("Unsupported external agent provider: {other}."),
            )),
        }
    }

    pub(super) fn not_found_message(self) -> &'static str {
        match self {
            Self::Agy => AGY_NOT_FOUND_MESSAGE,
            Self::Claude => CLAUDE_NOT_FOUND_MESSAGE,
        }
    }

    pub(super) async fn run<H: ExternalToolHandler>(
        self,
        config: ExternalLaunchConfig,
        context: &mut ExternalContext<'_, H>,
    ) -> Result<Option<PromptOutcome>, AgentLoopError> {
        match self {
            Self::Agy => AcpClient::run(config, context).await,
            Self::Claude => ClaudeClient::run(config, context).await,
        }
    }
}
