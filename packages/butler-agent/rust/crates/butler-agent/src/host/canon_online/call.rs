//! One Canon API call for a linked project: `POST /v1/canon/spaces/{id}/call`.
use super::*;
use butler_gateway::gateway::{AppCanonConflict, AppCanonTagExists};
use reqwest::Method;

use crate::host::app::runtime_ports::{signed_out, unavailable};

type Source = Arc<dyn std::error::Error + Send + Sync>;

impl CanonOnline {
    /// The server's `data` for one envelope. A create is sent once more after a lost
    /// response (its id is client-chosen, so the server returns the first result);
    /// nothing else is retried.
    pub(crate) async fn call(
        &self,
        link: &Value,
        envelope: Value,
    ) -> Result<Value, GatewayApplicationError> {
        let id = self.account.identity().await?.ok_or_else(signed_out)?;
        requests::same_account(link, &id)?;
        let space = link["space_id"].as_str().unwrap_or_default();
        let url = format!("/v1/canon{}/call", path(space));
        let create = envelope["resource"]
            .as_str()
            .is_some_and(|r| r.starts_with("create_"));
        let mut answer = self.post(&url, &id.token, &envelope).await;
        if answer.is_none() && create {
            answer = self.post(&url, &id.token, &envelope).await;
        }
        let Some((status, body)) = answer else {
            // Lost: every non-create write surfaces this code and the UI refetches; it is never retried.
            self.send_failed
                .store(true, std::sync::atomic::Ordering::Relaxed);
            return Err(unavailable());
        };
        if status == 404 && body["error"]["code"] == "canon_not_member" {
            // Removed, or the space is gone: the same end as the worker's (§4.5).
            self.detach(space).await;
            return Err(detached());
        }
        if !matches!(status, 200 | 201) {
            return Err(refused(status, &body));
        }
        // The server answered after a lost call: nudge the worker once (no nudge otherwise).
        if self
            .send_failed
            .swap(false, std::sync::atomic::Ordering::Relaxed)
        {
            self.nudge.send_modify(|n| *n = n.wrapping_add(1));
        }
        Ok(body["data"].clone())
    }

    /// One POST. `None` = lost: transport error or timeout, or a 2xx whose body is empty, unreadable, cut off,
    /// or has no `data`. Any other status returns its body (`Null` when it is not JSON).
    async fn post(&self, url: &str, token: &str, envelope: &Value) -> Option<(u16, Value)> {
        let response = self
            .account
            .send(Method::POST, url, Some(token), Some(envelope.clone()))
            .await
            .ok()?;
        let status = response.status().as_u16();
        let body = response.json::<Value>().await.ok();
        match (matches!(status, 200 | 201), body) {
            (true, Some(body)) if body.get("data").is_some() => Some((status, body)),
            (true, _) => None,
            (false, body) => Some((status, body.unwrap_or(Value::Null))),
        }
    }

    /// The server says the space is gone or this account was removed: the project's Canon becomes
    /// empty here (owner ruling 2026-11-26). Called by the worker and by `call` (§4.5).
    pub(super) async fn detach(&self, space: &str) -> bool {
        let space = space.to_owned();
        let ctx = store::runtime_context(chrono::Utc::now().timestamp_millis());
        let result = self
            .storage
            .canon_write(move |tx| store::online_detach(tx, &ctx, &space))
            .await;
        if let Err(error) = result {
            if !self
                .detach_failing
                .swap(true, std::sync::atomic::Ordering::Relaxed)
            {
                tracing::warn!(%error, "Canon online link could not be detached");
            }
            return false;
        }
        self.detach_failing
            .store(false, std::sync::atomic::Ordering::Relaxed);
        self.poke();
        true
    }
}

fn refused(status: u16, body: &Value) -> GatewayApplicationError {
    let error = &body["error"];
    let code = error["code"].as_str().unwrap_or("cloud_error");
    let message = error["message"]
        .as_str()
        .unwrap_or("The Butler service did not answer as expected.");
    let public = |source: Option<Source>| GatewayApplicationError::Public {
        status,
        code: code.into(),
        message: message.into(),
        source,
    };
    match (status, code) {
        (401, _) => signed_out(),
        (409, "conflict") => public(Some(Arc::new(AppCanonConflict {
            revision: error["current"]["revision"].as_i64().unwrap_or(0),
        }) as Source)),
        (409, "tag_exists") => public(Some(Arc::new(AppCanonTagExists {
            existing: error["existing"].clone(),
        }) as Source)),
        (500.., _) => unavailable(),
        _ => public(None),
    }
}

pub(crate) fn detached() -> GatewayApplicationError {
    GatewayApplicationError::Public {
        status: 409,
        code: "canon_online_detached".into(),
        message: "This project is no longer shared.".into(),
        source: None,
    }
}
