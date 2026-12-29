use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::TurnState;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TurnRecord {
    pub id: String,
    pub chat_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_message_id: Option<String>,
    pub state: TurnState,
    pub safe_status_label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub safe_error_code: Option<String>,
    pub retryable: bool,
    pub cancellable: bool,
    pub attempt: u64,
    pub created_at: String,
    pub updated_at: String,
    pub cursor: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub execution_controls: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub execution_model: Option<Value>,
    /// Nothing to notify about: posted inside quiet hours, or ended without a message. Omitted when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quiet: bool,
}
