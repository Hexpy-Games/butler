//! Per-turn tool registry for external agent loops.

use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::Mutex;
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tokio::sync::{mpsc, oneshot};

use crate::btcc::BtccError;

/// Tool schema exposed to an external agent through the per-turn MCP endpoint.
#[derive(Clone, Debug)]
pub struct ExternalToolDescriptor {
    pub name: String,
    pub description: String,
    pub parameters: Map<String, Value>,
}

impl From<&super::super::contracts::ModelRoundTool> for ExternalToolDescriptor {
    fn from(tool: &super::super::contracts::ModelRoundTool) -> Self {
        Self {
            name: tool.name.clone(),
            description: tool.description.clone(),
            parameters: tool.parameters.clone(),
        }
    }
}

/// Errors returned when an external agent queries or calls tools for a turn.
#[derive(Clone, Debug, thiserror::Error)]
pub enum ExternalTurnError {
    #[error("unknown external turn")]
    UnknownTurn,
    #[error("external turn closed")]
    TurnClosed,
    #[error("{0}")]
    CallFailed(String),
}

/// Outcome of classifying an external runner's built-in tool call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExternalClassifyOutcome {
    Allow,
    Deny(String),
}

/// A tool-list, tool-call, or tool-classification request routed from the gateway to the active turn.
pub(super) enum ToolRequest {
    List {
        reply: oneshot::Sender<Vec<ExternalToolDescriptor>>,
    },
    Call {
        name: String,
        arguments: Map<String, Value>,
        reply: oneshot::Sender<Result<Value, String>>,
    },
    Classify {
        name: String,
        arguments: Map<String, Value>,
        reply: oneshot::Sender<ExternalClassifyOutcome>,
    },
}

struct RegisteredTurn {
    token_digest: [u8; 32],
    sender: mpsc::UnboundedSender<ToolRequest>,
}

/// Shared map of active external turns (`turn_id` -> token digest + request channel).
#[derive(Default)]
pub struct ExternalTurnRegistry {
    turns: Mutex<HashMap<String, RegisteredTurn>>,
}

impl ExternalTurnRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub(super) fn register(
        &self,
        turn_id: &str,
    ) -> Result<(String, mpsc::UnboundedReceiver<ToolRequest>), BtccError> {
        let mut raw = [0u8; 32];
        SystemRandom::new().fill(&mut raw).map_err(|_| {
            BtccError::relayed(
                "external_turn_token_failed",
                "Failed to generate external turn token.",
            )
        })?;
        let token = hex_lower(&raw);
        let token_digest = sha256_bytes(token.as_bytes());
        let (sender, receiver) = mpsc::unbounded_channel();
        self.turns.lock().insert(
            turn_id.to_owned(),
            RegisteredTurn {
                token_digest,
                sender,
            },
        );
        Ok((token, receiver))
    }

    pub(super) fn unregister(&self, turn_id: &str) {
        self.turns.lock().remove(turn_id);
    }

    /// Constant-time check that `token` matches the registered SHA-256 digest for `turn_id`.
    pub fn authorize(&self, turn_id: &str, token: &str) -> bool {
        let candidate = sha256_bytes(token.as_bytes());
        let turns = self.turns.lock();
        turns
            .get(turn_id)
            .is_some_and(|entry| bool::from(entry.token_digest.ct_eq(&candidate)))
    }

    /// Requests the active turn's resolved tool surface.
    pub async fn list(
        &self,
        turn_id: &str,
    ) -> Result<Vec<ExternalToolDescriptor>, ExternalTurnError> {
        let sender = self
            .turns
            .lock()
            .get(turn_id)
            .map(|entry| entry.sender.clone())
            .ok_or(ExternalTurnError::UnknownTurn)?;
        let (reply, receiver) = oneshot::channel();
        sender
            .send(ToolRequest::List { reply })
            .map_err(|_| ExternalTurnError::TurnClosed)?;
        receiver.await.map_err(|_| ExternalTurnError::TurnClosed)
    }

    /// Executes one tool call inside the active turn.
    pub async fn call(
        &self,
        turn_id: &str,
        name: String,
        arguments: Map<String, Value>,
    ) -> Result<Value, ExternalTurnError> {
        let sender = self
            .turns
            .lock()
            .get(turn_id)
            .map(|entry| entry.sender.clone())
            .ok_or(ExternalTurnError::UnknownTurn)?;
        let (reply, receiver) = oneshot::channel();
        sender
            .send(ToolRequest::Call {
                name,
                arguments,
                reply,
            })
            .map_err(|_| ExternalTurnError::TurnClosed)?;
        let outcome = receiver.await.map_err(|_| ExternalTurnError::TurnClosed)?;
        outcome.map_err(ExternalTurnError::CallFailed)
    }

    /// Classifies an external runner's built-in tool call against Butler's access policy.
    pub async fn classify(
        &self,
        turn_id: &str,
        name: String,
        arguments: Map<String, Value>,
    ) -> Result<ExternalClassifyOutcome, ExternalTurnError> {
        let sender = self
            .turns
            .lock()
            .get(turn_id)
            .map(|entry| entry.sender.clone())
            .ok_or(ExternalTurnError::UnknownTurn)?;
        let (reply, receiver) = oneshot::channel();
        sender
            .send(ToolRequest::Classify {
                name,
                arguments,
                reply,
            })
            .map_err(|_| ExternalTurnError::TurnClosed)?;
        receiver.await.map_err(|_| ExternalTurnError::TurnClosed)
    }
}

/// Ensures an external turn is unregistered on every exit path.
pub(super) struct RegistrationGuard {
    registry: Arc<ExternalTurnRegistry>,
    turn_id: String,
}

impl RegistrationGuard {
    pub(super) fn new(registry: Arc<ExternalTurnRegistry>, turn_id: String) -> Self {
        Self { registry, turn_id }
    }
}

impl Drop for RegistrationGuard {
    fn drop(&mut self) {
        self.registry.unregister(&self.turn_id);
    }
}

fn sha256_bytes(input: &[u8]) -> [u8; 32] {
    Sha256::digest(input).into()
}

fn hex_lower(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}
