use super::{HttpError, browser_session::new_digits};
use crate::gateway::{GatewayApplication, PairingInvite};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub(in crate::gateway::http) struct InviteRegistry {
    application: Arc<dyn GatewayApplication>,
}

impl InviteRegistry {
    pub(super) fn new(application: Arc<dyn GatewayApplication>) -> Self {
        Self { application }
    }

    pub(in crate::gateway::http) async fn create(
        &self,
        uses: u32,
        days: u32,
        now: u64,
    ) -> Result<(PairingInvite, String), HttpError> {
        for _ in 0..3 {
            let code = new_digits(12);
            butler_log::register_ephemeral_secret(&code);
            let invite = PairingInvite {
                id: uuid::Uuid::new_v4().to_string(),
                code_hash: Sha256::digest(code.as_bytes()).into(),
                uses_left: uses,
                expires_at: now + u64::from(days) * 86400,
                created_at: now,
            };
            if self.application.save_invite(invite.clone()).await? {
                return Ok((invite, code));
            }
        }
        Err(HttpError::Internal)
    }

    pub(super) async fn redeem(&self, code: &str, now: u64) -> Result<bool, HttpError> {
        Ok(self
            .application
            .redeem_invite(Sha256::digest(code.as_bytes()).into(), now)
            .await?)
    }

    pub(in crate::gateway::http) async fn list(
        &self,
        now: u64,
    ) -> Result<Vec<PairingInvite>, HttpError> {
        Ok(self.application.list_invites(now).await?)
    }

    pub(in crate::gateway::http) async fn revoke(
        &self,
        id: Option<&str>,
        now: u64,
    ) -> Result<(), HttpError> {
        Ok(self
            .application
            .revoke_invites(id.map(str::to_owned), now)
            .await?)
    }
}
