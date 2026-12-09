//! Per-turn external agent MCP port exposed to the App gateway.

use butler_turn::btcc::{ExternalClassifyOutcome, ExternalToolDescriptor};
use serde_json::{Map, Value};

use super::{ApplicationFuture, GatewayApplicationError};

pub trait AppExternalTurnPort: Send + Sync {
    fn authorize(&self, turn_id: &str, token: &str) -> bool;

    fn list(&self, turn_id: String) -> ApplicationFuture<Vec<ExternalToolDescriptor>>;

    fn call(
        &self,
        turn_id: String,
        name: String,
        arguments: Map<String, Value>,
    ) -> ApplicationFuture<Value>;

    fn classify(
        &self,
        turn_id: String,
        name: String,
        arguments: Map<String, Value>,
    ) -> ApplicationFuture<ExternalClassifyOutcome>;
}

/// Fallback port when no external turn registry is composed.
pub struct UnavailableExternalTurns;

impl AppExternalTurnPort for UnavailableExternalTurns {
    fn authorize(&self, _turn_id: &str, _token: &str) -> bool {
        false
    }

    fn list(&self, _turn_id: String) -> ApplicationFuture<Vec<ExternalToolDescriptor>> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }

    fn call(
        &self,
        _turn_id: String,
        _name: String,
        _arguments: Map<String, Value>,
    ) -> ApplicationFuture<Value> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }

    fn classify(
        &self,
        _turn_id: String,
        _name: String,
        _arguments: Map<String, Value>,
    ) -> ApplicationFuture<ExternalClassifyOutcome> {
        Box::pin(async { Err(GatewayApplicationError::internal()) })
    }
}
