//! The older ChatGPT sign-in through the Codex public client. Its stored sign-in is its own file; it never reads or writes the official one.
use super::{
    ChatGptAccountState, ChatGptAccountStatus as Status, Error, SignInAttempt, SignInKind,
    SignInOutcome, authority, store,
};
use crate::models::ProviderAuth;
use crate::models::configuration::auth::{AuthError, AuthOwner, chatgpt_error};
use crate::models::configuration::{ModelConfiguration, ModelConfigurationEnvironment};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub const CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";
pub const SCOPES: &str = "openid profile email offline_access";
pub const ORIGINATOR: &str = "butler";
pub const DEFAULT_API_BASE: &str = "https://chatgpt.com/backend-api/codex";
pub const CALLBACK_PORT: &str = "1455";
const FILE: &str = "chatgpt-codex.json";

/// The official folder with this method's own file, which its lock, sealing
/// and atomic writes follow.
pub(super) fn paths(official: store::Paths) -> store::Paths {
    store::Paths {
        registration: official.registration.with_file_name(FILE),
        ..official
    }
}

fn endpoints(issuer: &str) -> authority::Discovery {
    authority::Discovery {
        issuer: issuer.to_owned(),
        authorization_endpoint: format!("{issuer}/oauth/authorize"),
        token_endpoint: format!("{issuer}/oauth/token"),
        revocation_endpoint: format!("{issuer}/oauth/revoke"),
        // The Codex sign-in verifies no ID token.
        jwks_uri: String::new(),
    }
}

pub fn authorize_url(attempt: &SignInAttempt, redirect: &str) -> Result<url::Url, Error> {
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
            &crate::models::configuration::pkce_challenge(&attempt.verifier),
        ),
        ("code_challenge_method", "S256"),
        ("id_token_add_organizations", "true"),
        ("codex_cli_simplified_flow", "true"),
        ("originator", ORIGINATOR),
    ]);
    Ok(url)
}

fn registration(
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
    let scopes = token["scope"]
        .as_str()
        .unwrap_or("")
        .split_whitespace()
        .collect::<Vec<_>>();
    Ok(
        json!({"schema_version":1, "issuer":attempt.discovery.issuer, "client_id":CLIENT_ID,
        "subject":non_empty(&access["sub"]).unwrap_or(account), "email":email, "name":id["name"],
        "account_id":account, "access_token":token["access_token"],
        "refresh_token":token["refresh_token"], "token_type":"Bearer",
        "expires_at":now.saturating_add(token["expires_in"].as_i64().unwrap_or(3600).saturating_mul(1000)),
        "earliest_refresh_at":token["earliest_refresh_at"].as_i64().and_then(|s| s.checked_mul(1000)),
        "scopes":scopes, "sign_in_required":null, "signed_in_at":iso, "updated_at":iso}),
    )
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

fn user_agent(environment: &ModelConfigurationEnvironment) -> String {
    let fact = |value: &Option<String>| value.clone().unwrap_or_else(|| "unknown".to_owned());
    format!(
        "butler ({} {}; {})",
        fact(&environment.os_platform),
        fact(&environment.os_release),
        fact(&environment.os_arch)
    )
}

/// Opaque registration identity; never a wire field.
fn identity(raw: &Value) -> Option<String> {
    let client = non_empty(&raw["client_id"])?;
    let subject = non_empty(&raw["subject"])?;
    let account = non_empty(&raw["account_id"])?;
    let digest = Sha256::digest(format!("{client}\n{subject}\n{account}"));
    Some(format!("{digest:x}")[..16].into())
}

impl ModelConfiguration {
    pub fn codex_api_base(&self) -> &str {
        self.environment
            .chatgpt_codex_api_base_url
            .as_deref()
            .unwrap_or(DEFAULT_API_BASE)
            .trim_end_matches('/')
    }
    pub fn codex_callback_port(&self) -> &str {
        self.environment
            .chatgpt_codex_oauth_port
            .as_deref()
            .unwrap_or(CALLBACK_PORT)
    }
    fn codex_issuer(&self) -> &str {
        self.environment
            .chatgpt_auth_issuer
            .as_deref()
            .unwrap_or(super::DEFAULT_ISSUER)
            .trim_end_matches('/')
    }
    async fn codex_paths(&self) -> Result<store::Paths, Error> {
        Ok(paths(self.chatgpt_paths().await?))
    }
    pub async fn codex_account(&self) -> Result<ChatGptAccountState, Error> {
        let raw = match store::read(&self.codex_paths().await?.registration).await {
            Err("remote_key_pending") => json!({}),
            result => result?,
        };
        let registered = non_empty(&raw["client_id"]).is_some();
        let status = if super::signed_in(&raw) {
            Status::SignedIn
        } else if registered {
            Status::SignInRequired
        } else {
            Status::SignedOut
        };
        Ok(ChatGptAccountState {
            status,
            label: registered.then(|| super::label(&raw)),
            plan_notice_pending: false,
            legacy_prompt_pending: false,
        })
    }
    pub fn codex_prepare(&self) -> Result<SignInAttempt, Error> {
        let issuer = self.codex_issuer();
        authority::validate_url(issuer, issuer)?;
        Ok(SignInAttempt {
            registration: json!({}),
            discovery: endpoints(issuer),
            client_id: CLIENT_ID.into(),
            new_registration: false,
            host_id: String::new(),
            verifier: crate::models::configuration::generate_pkce_verifier(),
            state: crate::models::configuration::generate_pkce_verifier(),
            nonce: String::new(),
            kind: SignInKind::Codex,
        })
    }
    pub async fn codex_exchange(
        &self,
        attempt: &SignInAttempt,
        code: &str,
        redirect: &str,
    ) -> Result<Value, Error> {
        let mut response = self
            .chatgpt_authority
            .client()?
            .post(&attempt.discovery.token_endpoint)
            .phase(butler_log::http::Phase::current().sensitive())
            .header(reqwest::header::ACCEPT, "application/json")
            .form(&[
                ("grant_type", "authorization_code"),
                ("client_id", attempt.client_id.as_str()),
                ("code", code),
                ("code_verifier", &attempt.verifier),
                ("redirect_uri", redirect),
            ])
            .send()
            .await
            .map_err(|_| "oauth_exchange_failed")?;
        let success = response.status() == reqwest::StatusCode::OK;
        let token = authority::response_value(&mut response).await?;
        if !success {
            return Err(
                if token["error"] == "invalid_grant"
                    || token
                        .pointer("/error/code")
                        .is_some_and(|c| c == "invalid_grant")
                {
                    "oauth_code_expired"
                } else {
                    "oauth_exchange_failed"
                },
            );
        }
        registration(
            attempt,
            &token,
            self.clock.now_epoch_millis(),
            &self.clock.now_iso(),
        )
    }
    pub async fn codex_save(&self, registration: Value) -> Result<SignInOutcome, Error> {
        let paths = self.codex_paths().await?;
        let label = super::label(&registration);
        store::update(&paths, paths.registration.clone(), move |raw| {
            *raw = registration;
            Ok(())
        })
        .await?;
        self.chatgpt_changed();
        Ok(SignInOutcome {
            label,
            plan_enabled: true,
        })
    }
    pub async fn codex_sign_out(&self) -> Result<bool, Error> {
        let paths = self.codex_paths().await?;
        let registration = store::read(&paths.registration).await?;
        // The token goes only to the issuer that gave it.
        let issuer = registration["issuer"]
            .as_str()
            .map(|issuer| issuer.trim_end_matches('/'))
            .filter(|issuer| authority::validate_url(issuer, issuer).is_ok());
        let revoked = match (non_empty(&registration["refresh_token"]), issuer) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(token), Some(issuer)) => {
                let request = self
                    .chatgpt_authority
                    .client()?
                    .post(endpoints(issuer).revocation_endpoint)
                    .phase(butler_log::http::Phase::current().sensitive())
                    .json(&json!({
                        "token": token,
                        "token_type_hint": "refresh_token",
                        "client_id": registration["client_id"],
                    }))
                    .send();
                tokio::time::timeout(std::time::Duration::from_secs(5), request)
                    .await
                    .is_ok_and(|sent| {
                        sent.is_ok_and(|response| response.status() == reqwest::StatusCode::OK)
                    })
            }
        };
        if registration != json!({}) {
            store::update(&paths, paths.registration.clone(), |raw| {
                raw["access_token"] = Value::Null;
                raw["refresh_token"] = Value::Null;
                raw["sign_in_required"] = "signed_out".into();
                raw["updated_at"] = chrono::Utc::now().to_rfc3339().into();
                Ok(())
            })
            .await?;
        }
        self.chatgpt_changed();
        Ok(revoked)
    }
    pub async fn codex_catalog(&self, value: &mut Value) {
        let signed = self
            .codex_account()
            .await
            .is_ok_and(|account| account.status == Status::SignedIn);
        if let Some(models) = value["registered_models"].as_array_mut() {
            for model in models {
                if model["auth_type"] == "chatgpt_codex" {
                    model["availability"] =
                        if signed { "ready" } else { "sign_in_required" }.into();
                }
            }
        }
    }
}

impl AuthOwner<'_> {
    pub(in crate::models::configuration) async fn resolve_codex(
        &self,
        rejected: Option<&str>,
    ) -> Result<ProviderAuth, AuthError> {
        let paths = paths(store::paths(
            self.data_root,
            self.environment.chatgpt_auth_dir.as_deref(),
        ));
        let raw = store::read(&paths.registration)
            .await
            .map_err(chatgpt_error)?;
        validate(&raw)?;
        let raw = super::refresh::resolve(self, paths, raw, rejected)
            .await
            .map_err(|error| {
                if error.code == "chatgpt_sign_in_required" {
                    sign_in_required()
                } else {
                    error
                }
            })?;
        let (registration, account_id) = validate(&raw)?;
        let token = raw["access_token"].as_str().ok_or_else(sign_in_required)?;
        butler_log::register_secret(token);
        Ok(ProviderAuth::ChatGptCodex {
            authorization: zeroize::Zeroizing::new(format!("Bearer {token}")),
            account_id,
            user_agent: user_agent(self.environment),
            registration,
        })
    }
}
/// The registration identity and account of a signed-in file.
fn validate(raw: &Value) -> Result<(String, String), AuthError> {
    if raw["client_id"] != CLIENT_ID || !raw["sign_in_required"].is_null() || !super::signed_in(raw)
    {
        return Err(sign_in_required());
    }
    let account_id = non_empty(&raw["account_id"]).ok_or_else(sign_in_required)?;
    let registration = identity(raw).ok_or_else(sign_in_required)?;
    Ok((registration, account_id.to_owned()))
}
fn sign_in_required() -> AuthError {
    chatgpt_error("chatgpt_codex_sign_in_required")
}

pub(super) async fn refresh(client: &butler_log::http::Client, raw: &Value) -> Option<Value> {
    let issuer = raw["issuer"].as_str()?.trim_end_matches('/');
    let response = client
        .post(endpoints(issuer).token_endpoint)
        .phase(butler_log::http::Phase::current().sensitive())
        .timeout(std::time::Duration::from_secs(10))
        .header("accept", "application/json")
        .form(&[
            ("grant_type", "refresh_token"),
            ("client_id", raw["client_id"].as_str()?),
            ("refresh_token", raw["refresh_token"].as_str()?),
        ])
        .send()
        .await
        .ok()?;
    // This endpoint answers 401 for every ended session, whatever the body says.
    if response.status().as_u16() == 401 {
        return Some(json!({"error":"invalid_grant"}));
    }
    super::refresh::read_token(response).await
}
