//! The Codex public-client sign-in, a second choice for accounts the official one refuses.
use super::{Error, SignInAttempt, authority};
use crate::models::configuration::ModelConfigurationEnvironment;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};

pub const CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";
pub const SCOPES: &str = "openid profile email offline_access";
pub const ORIGINATOR: &str = "butler";
pub const DEFAULT_API_BASE: &str = "https://chatgpt.com/backend-api/codex";

pub(super) fn endpoints(issuer: &str) -> authority::Discovery {
    authority::Discovery {
        issuer: issuer.to_owned(),
        authorization_endpoint: format!("{issuer}/oauth/authorize"),
        token_endpoint: format!("{issuer}/oauth/token"),
        revocation_endpoint: format!("{issuer}/oauth/revoke"),
        // The legacy sign-in verifies no ID token.
        jwks_uri: String::new(),
    }
}

pub(super) fn authorize_url(attempt: &SignInAttempt, redirect: &str) -> Result<url::Url, Error> {
    let mut url = url::Url::parse(&attempt.discovery.authorization_endpoint)
        .map_err(|_| "oauth_discovery_unavailable")?;
    url.query_pairs_mut().clear().extend_pairs([
        ("response_type", "code"),
        ("client_id", attempt.client_id.as_str()),
        ("redirect_uri", redirect),
        ("scope", SCOPES),
        ("state", &attempt.state),
        (
            "code_challenge",
            &super::super::pkce_challenge(&attempt.verifier),
        ),
        ("code_challenge_method", "S256"),
        ("id_token_add_organizations", "true"),
        ("codex_cli_simplified_flow", "true"),
        ("originator", ORIGINATOR),
    ]);
    Ok(url)
}

pub(super) fn registration(
    attempt: &SignInAttempt,
    token: &Value,
    now: i64,
    iso: &str,
) -> Result<Value, Error> {
    for key in ["access_token", "refresh_token"] {
        if let Some(secret) = token[key].as_str() {
            butler_log::register_secret(secret);
        }
    }
    if ["access_token", "refresh_token"]
        .iter()
        .any(|key| token[*key].as_str().is_none_or(str::is_empty))
    {
        return Err("oauth_exchange_incomplete");
    }
    let access = token["access_token"]
        .as_str()
        .and_then(claims)
        .ok_or("oauth_exchange_incomplete")?;
    let account = non_empty(&access["https://api.openai.com/auth"]["chatgpt_account_id"])
        .ok_or("oauth_exchange_incomplete")?;
    let id = token["id_token"]
        .as_str()
        .and_then(claims)
        .unwrap_or(Value::Null);
    let email = [&id["email"], &access["email"]]
        .into_iter()
        .find_map(non_empty);
    let claims = json!({
        "sub": non_empty(&access["sub"]).unwrap_or(account),
        "email": email,
        "name": id["name"],
    });
    let mut registration =
        super::exchange::registration(attempt, CLIENT_ID, token, &claims, now, iso);
    registration["sign_in"] = "legacy".into();
    registration["account_id"] = account.into();
    Ok(registration)
}

fn non_empty(value: &Value) -> Option<&str> {
    value.as_str().filter(|s| !s.is_empty())
}

fn claims(token: &str) -> Option<Value> {
    let part = token.split('.').nth(1)?.trim_end_matches('=');
    let bytes = URL_SAFE_NO_PAD.decode(part).ok()?;
    serde_json::from_slice::<Value>(&bytes)
        .ok()
        .filter(Value::is_object)
}

pub(in crate::models::configuration) fn user_agent(
    environment: &ModelConfigurationEnvironment,
) -> String {
    let fact = |value: &Option<String>| value.clone().unwrap_or_else(|| "unknown".to_owned());
    format!(
        "butler ({} {}; {})",
        fact(&environment.os_platform),
        fact(&environment.os_release),
        fact(&environment.os_arch)
    )
}
