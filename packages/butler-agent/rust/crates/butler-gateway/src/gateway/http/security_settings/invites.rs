use super::{HttpError, HttpState, links, ok, read_body_with_limit};
use axum::{
    body::Body,
    http::{Method, Request},
    response::Response,
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
struct CreateInvite {
    uses: u32,
    days: u32,
}

impl Default for CreateInvite {
    fn default() -> Self {
        Self { uses: 1, days: 7 }
    }
}

pub(super) async fn route(
    state: Arc<HttpState>,
    request: Request<Body>,
) -> Result<Response, HttpError> {
    let now = state.devices.now();
    let invites = state.devices.invites();
    match (request.method().clone(), request.uri().path()) {
        (Method::POST, "/security/invites") => create(&state, request).await,
        (Method::GET, "/security/invites") => ok(invites.list(now).await?),
        (Method::DELETE, path) if path.starts_with("/security/invites/") => {
            let id = path.trim_start_matches("/security/invites/");
            let id = uuid::Uuid::parse_str(id)
                .map_err(|_| HttpError::public(400, "invalid_invite_id", "Invalid invite ID."))?;
            invites.revoke(Some(&id.to_string()), now).await?;
            ok(json!({"revoked": true}))
        }
        _ => Err(HttpError::public(404, "not_found", "Route not found.")),
    }
}

async fn create(state: &HttpState, request: Request<Body>) -> Result<Response, HttpError> {
    let body = read_body_with_limit(request.into_body(), 1024).await?;
    let CreateInvite { uses, days } =
        serde_json::from_slice(&body).map_err(|_| HttpError::invalid_json())?;
    if !(1..=20).contains(&uses) || !(1..=30).contains(&days) {
        return Err(HttpError::public(
            400,
            "invalid_request",
            "uses must be 1-20 and days 1-30.",
        ));
    }
    let _change = state.remote.changes.lock().await;
    let (invite, code) = state
        .devices
        .invites()
        .create(uses, days, state.devices.now())
        .await?;
    let addresses = links::pair_addresses(state);
    let relay = state
        .tunnel
        .as_ref()
        .and_then(super::super::tunnel::Tunnel::pair_params);
    let link = links::pair_link(&addresses, &code, relay);
    ok(json!({
        "id": invite.id,
        "code": code,
        "uses_left": invite.uses_left,
        "expires_at": invite.expires_at,
        "created_at": invite.created_at,
        "addresses": addresses,
        "link": link,
    }))
}
