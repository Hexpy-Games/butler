//! The Codex public-client routes of the fake authority.
use super::{FakeChatGptAuthority, State as Authority};
use axum::{
    Json, Router,
    extract::{Form, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::Arc};

const CLIENT: &str = "app_EMoamEEZ73f0CkXaXp7hrann";

#[derive(Default)]
pub(in crate::e2e) struct Access {
    /// The newest access token, the only one the codex route accepts.
    valid: Option<String>,
    /// Every access token this route has issued.
    issued: Vec<String>,
    refuse_refresh: bool,
    refuse_exchange: bool,
    omit_account: bool,
}

pub(super) fn router() -> Router<Arc<Authority>> {
    Router::new()
        .route("/oauth/authorize", get(authorize))
        .route("/oauth/token", post(token))
        .route("/oauth/revoke", post(revoke))
        .route("/e2e/codex-access", get(access))
}

impl FakeChatGptAuthority {
    pub fn expire_codex_access(&self) {
        self.codex_access().valid = None;
    }
    pub fn refuse_codex_refresh(&self, refuse: bool) {
        self.codex_access().refuse_refresh = refuse;
    }
    pub fn refuse_codex_exchange(&self, refuse: bool) {
        self.codex_access().refuse_exchange = refuse;
    }
    pub fn omit_codex_account(&self, omit: bool) {
        self.codex_access().omit_account = omit;
    }
    fn codex_access(&self) -> std::sync::MutexGuard<'_, Access> {
        lock(&self.state.codex)
    }
}

fn lock<T>(value: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

async fn authorize(
    State(state): State<Arc<Authority>>,
    headers: HeaderMap,
    Query(params): Query<BTreeMap<String, String>>,
) -> Response {
    state.record("codex_authorize", &params, &headers);
    let get = |key: &str| params.get(key).map(String::as_str).unwrap_or("");
    let Ok(mut redirect) = url::Url::parse(get("redirect_uri")) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let valid = get("response_type") == "code"
        && get("client_id") == CLIENT
        && get("scope") == "openid profile email offline_access"
        && get("code_challenge_method") == "S256"
        && !get("code_challenge").is_empty()
        && !get("state").is_empty()
        && get("id_token_add_organizations") == "true"
        && get("codex_cli_simplified_flow") == "true"
        && get("originator") == "butler"
        && ["nonce", "resource", "ext_agent_host_id"]
            .iter()
            .all(|key| !params.contains_key(*key))
        && redirect.scheme() == "http"
        && redirect.host_str() == Some("localhost")
        && redirect.path() == "/auth/callback"
        && redirect.port().is_some();
    if !valid {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let code = uuid::Uuid::new_v4().to_string();
    state.issue(&code);
    redirect
        .query_pairs_mut()
        .append_pair("state", get("state"))
        .append_pair("code", &code);
    lock(&state.grants).insert(code, params.clone());
    (
        StatusCode::FOUND,
        [(axum::http::header::LOCATION, redirect.as_str())],
    )
        .into_response()
}

fn failure(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}

async fn token(
    State(state): State<Arc<Authority>>,
    headers: HeaderMap,
    Form(params): Form<BTreeMap<String, String>>,
) -> Response {
    state.record("codex_token", &params, &headers);
    let get = |key: &str| params.get(key).map(String::as_str).unwrap_or("");
    if get("grant_type") == "refresh_token" {
        if lock(&state.codex).refuse_refresh {
            return failure(
                StatusCode::UNAUTHORIZED,
                json!({"error":{"code":"session_ended"}}),
            );
        }
        let mut refresh = lock(&state.refresh);
        let owned = refresh
            .get(get("refresh_token"))
            .is_some_and(|client| client == get("client_id"));
        if !owned || params.contains_key("resource") {
            return failure(StatusCode::BAD_REQUEST, json!({"error":"invalid_grant"}));
        }
        refresh.remove(get("refresh_token"));
        drop(refresh);
        return issue(&state);
    }
    if lock(&state.codex).refuse_exchange {
        return failure(StatusCode::FORBIDDEN, json!({"error":"access_denied"}));
    }
    let grant = lock(&state.grants).remove(get("code"));
    let valid = grant.is_some_and(|grant| {
        get("grant_type") == "authorization_code"
            && !params.contains_key("resource")
            && ["client_id", "redirect_uri"]
                .iter()
                .all(|key| grant.get(*key).is_some_and(|v| v == get(key)))
            && grant.get("code_challenge").is_some_and(|challenge| {
                *challenge == B64.encode(Sha256::digest(get("code_verifier")))
            })
    });
    if !valid {
        return failure(StatusCode::BAD_REQUEST, json!({"error":"invalid_grant"}));
    }
    issue(&state)
}

fn jwt(claims: &Value) -> String {
    let header = json!({"alg":"RS256","typ":"JWT"});
    format!(
        "{}.{}.sig",
        B64.encode(header.to_string()),
        B64.encode(claims.to_string())
    )
}

fn issue(state: &Authority) -> Response {
    let mut claims = json!({"sub":"e2e-subject", "jti":uuid::Uuid::new_v4().to_string()});
    if !lock(&state.codex).omit_account {
        claims["https://api.openai.com/auth"] = json!({"chatgpt_account_id":"e2e-account"});
    }
    let access = jwt(&claims);
    let id = jwt(&json!({"email":"e2e-user@example.com"}));
    let refresh = format!("refresh-{}", uuid::Uuid::new_v4());
    for secret in [&access, &id, &refresh] {
        state.issue(secret);
    }
    lock(&state.refresh).insert(refresh.clone(), CLIENT.into());
    {
        let mut codex = lock(&state.codex);
        codex.valid = Some(access.clone());
        codex.issued.push(access.clone());
    }
    Json(json!({"access_token":access, "id_token":id, "refresh_token":refresh, "expires_in":3600}))
        .into_response()
}

async fn revoke(
    State(state): State<Arc<Authority>>,
    headers: HeaderMap,
    Json(params): Json<BTreeMap<String, String>>,
) -> StatusCode {
    state.record("codex_revoke", &params, &headers);
    StatusCode::OK
}

/// Harness-only check used by the stub provider: 200 for the valid token,
/// 403 for any other codex-issued one, else 401.
async fn access(State(state): State<Arc<Authority>>, headers: HeaderMap) -> StatusCode {
    let sent = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    let codex = lock(&state.codex);
    if sent.is_some() && codex.valid.as_deref() == sent {
        StatusCode::OK
    } else if codex
        .issued
        .iter()
        .any(|token| Some(token.as_str()) == sent)
    {
        StatusCode::FORBIDDEN
    } else {
        StatusCode::UNAUTHORIZED
    }
}
