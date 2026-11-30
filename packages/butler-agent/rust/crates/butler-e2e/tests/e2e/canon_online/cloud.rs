//! The one place that chooses the cloud the Canon-online E2E runs against: the real butler-cloud
//! API Worker (`wrangler dev --local` at E2E/cloud-commit), one proxy per device email.
use super::{A, B, Device};
use butler_e2e::e2e::{
    HarnessError,
    cloud_worker::{CloudWorker, proxy::Proxy},
};
use serde_json::json;

pub(super) struct Cloud {
    _worker: CloudWorker,
    proxies: Vec<(&'static str, Proxy)>,
}
impl Cloud {
    /// None: skipped (logged by CloudWorker::start) because no butler-cloud checkout is configured.
    pub(super) async fn start() -> Result<Option<Self>, HarnessError> {
        let Some(worker) = CloudWorker::start().await? else {
            return Ok(None);
        };
        let mut proxies = Vec::new();
        for email in [A, B] {
            proxies.push((email, Proxy::start(worker.url()).await?));
        }
        Ok(Some(Self {
            _worker: worker,
            proxies,
        }))
    }
    fn proxy(&self, email: &str) -> &Proxy {
        &self
            .proxies
            .iter()
            .find(|(known, _)| *known == email)
            .unwrap()
            .1
    }
    pub(super) fn url_for(&self, email: &str) -> String {
        self.proxy(email).url()
    }
    /// `inviter` invites `email` to `project` as `role`; returns the token the dev Worker returns.
    pub(super) async fn invite(
        &self,
        inviter: &Device,
        project: &str,
        email: &str,
        role: &str,
    ) -> String {
        let reply = inviter
            .online(
                json!({"action": "invite", "project_id": project, "email": email, "role": role}),
            )
            .await;
        reply["dev_token"].as_str().unwrap().to_owned()
    }
    pub(super) fn cut(&self, email: &str, cut: bool) {
        self.proxy(email).cut(cut);
    }
    /// The worker's member reads refused while `email` was cut.
    pub(super) fn refused(&self, email: &str) -> usize {
        self.proxy(email).refused()
    }
    pub(super) fn calls(&self, email: &str) -> usize {
        self.proxy(email).calls()
    }
    /// The worker's connection attempts from `email` (members reads and socket upgrades).
    pub(super) fn attempts(&self, email: &str) -> usize {
        self.proxy(email).attempts()
    }
    pub(super) fn sockets(&self, email: &str) -> usize {
        self.proxy(email).sockets()
    }
}
