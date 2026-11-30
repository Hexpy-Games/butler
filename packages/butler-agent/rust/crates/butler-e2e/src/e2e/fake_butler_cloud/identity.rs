use axum::http::HeaderMap;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::State;

impl State {
    pub(super) fn bearer(&self, headers: &HeaderMap) -> Option<(u64, String)> {
        let id = headers
            .get("authorization")?
            .to_str()
            .ok()?
            .strip_prefix("Bearer bct_fake")?
            .parse()
            .ok()?;
        let emails = self
            .emails
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Some((id, emails.get(&id)?.clone()))
    }
}

pub(super) fn account(email: &str) -> Value {
    let hash = format!("{:x}", Sha256::digest(email.as_bytes()));
    json!({"id": format!("acc_{}", &hash[..16]), "email": email})
}
