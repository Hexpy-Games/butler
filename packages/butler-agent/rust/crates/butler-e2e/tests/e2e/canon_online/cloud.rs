//! The one place that chooses the cloud the Canon-online E2E runs against. Today the Rust fake
//! (src/e2e/fake_butler_cloud/canon*.rs). The scenarios use only this type, so a switch to the real
//! butler-cloud Worker changes this file and nothing in the scenarios.
use super::Device;
use butler_e2e::e2e::{HarnessError, fake_butler_cloud::FakeButlerCloud};
use serde_json::json;

pub(super) struct Cloud(FakeButlerCloud);
impl Cloud {
    pub(super) async fn start() -> Result<Self, HarnessError> {
        Ok(Self(FakeButlerCloud::start().await?))
    }
    /// The API URL `email`'s device uses (on the fake, one URL for every device).
    pub(super) fn url_for(&self, _email: &str) -> String {
        self.0.url.clone()
    }
    /// `inviter` invites `email` to `project` as `role`; returns the invite token.
    pub(super) async fn invite(
        &self,
        inviter: &Device,
        project: &str,
        email: &str,
        role: &str,
    ) -> String {
        inviter
            .online(
                json!({"action": "invite", "project_id": project, "email": email, "role": role}),
            )
            .await;
        self.0.invite_token(email).unwrap()
    }
    /// Cuts or restores `email`'s network to the Canon API.
    pub(super) fn cut(&self, email: &str, cut: bool) {
        self.0.cut_canon(email, cut);
    }
    /// Canon requests refused while `email` was cut (the worker's members reads, socket attempts).
    pub(super) fn refused(&self, email: &str) -> usize {
        self.0.canon_refused(email)
    }
    /// `/call` requests from `email`.
    pub(super) fn calls(&self, email: &str) -> usize {
        self.0.canon_calls(email)
    }
    /// Open Canon sockets of `email`.
    pub(super) fn sockets(&self, email: &str) -> usize {
        self.0.canon_sockets(email)
    }
}
