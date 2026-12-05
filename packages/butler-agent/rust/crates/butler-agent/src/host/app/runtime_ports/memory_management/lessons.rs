use super::{AppMemoryManagement, GatewayApplicationError, Value, encode, json};

impl AppMemoryManagement {
    pub(super) async fn lessons_digest(&self) -> Result<Value, GatewayApplicationError> {
        match self.daily.feedback().digest().await {
            Some(digest) => encode(digest),
            None => Ok(json!({})),
        }
    }
}
