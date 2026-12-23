//! A delegated child without a backup chain of its own follows the chat's backups at admission.
use super::DefaultTurnPreparation;
use crate::workspace::StoredSessionBinding;
use serde_json::{Value, json};

impl DefaultTurnPreparation {
    pub(super) async fn followed_fallback(
        &self,
        mut binding: StoredSessionBinding,
        child: bool,
    ) -> StoredSessionBinding {
        let own = binding
            .metadata
            .as_ref()
            .and_then(|m| m.get("model_fallback"))
            .and_then(|v| v.get("enabled"))
            .and_then(Value::as_bool)
            == Some(true);
        let Some(resolve) = self.chat_fallback.as_ref().filter(|_| child && !own) else {
            return binding;
        };
        match resolve().await {
            Ok(fallback) => {
                binding
                    .metadata
                    .get_or_insert_default()
                    .insert("model_fallback".into(), json!(fallback));
            }
            Err(error) => tracing::warn!(
                category = "model",
                event = "model.fallback.unavailable",
                code = error.code(),
                "Chat backup models unavailable"
            ),
        }
        binding
    }
}
