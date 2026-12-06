//! Request admission for the App gateway, in order: Host check, Origin
//! allowlist, CORS preflight (before auth), then one credential: the bearer
//! token, the browser-session cookie from a connection code (used only by
//! the Butler page itself, see [`fetch_metadata`]), a paired phone's device
//! token, or a signed URL for one message file.
//!
//! The Host/Origin policy and the token can change while the gateway runs
//! (Settings → Security): each request reads the current ones once, and
//! keeps the key set it was authorized under ([`KeySet`]).

mod browser_session;
mod device_pair;
mod devices;
mod invites;
pub(super) use connect::connect_request;
pub(super) use device_pair::{
    DEVICE_PAIR_PATH, DEVICE_PUSH_PATH, DEVICE_SELF_PATH, device_self_request, pair_device_request,
    push_status_request, revoke_self_request, set_push_request,
};
pub(super) use devices::{DeviceAuth, DeviceRegistry};
mod client_place;
mod connect;
mod connect_page;
mod cors;
mod fetch_metadata;
mod keys;
pub(super) mod lan;
mod pairing_limit;
mod request_policy;
mod signed_urls;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, Method, Request, StatusCode, Uri, header};
use axum::response::Response;
use parking_lot::RwLock;
use tokio_util::sync::CancellationToken;

pub(super) use client_place::is_local_client;
pub(super) use connect::CONNECT_PATH;
pub(super) use cors::{apply as apply_cors, preflight};
pub(super) use keys::KeySet;
pub(super) use pairing_limit::PairingLimits;
pub(super) use request_policy::{RequestOrigin, require_json_body};

use super::{HttpError, error::json, static_ui};
use crate::gateway::ADMIN_CREDENTIAL_HEADER;
use crate::gateway::auth::{self, LocalAuthConfig};
use crate::gateway::crypto::constant_time_eq;
use crate::gateway::protocol::{APP_PROTOCOL_VERSION, ApiEnvelope};
use connect_page::ConnectPage;
use fetch_metadata::SessionRefusal;
use keys::{Keyed, SigningKey};
pub(in crate::gateway) use request_policy::RequestPolicy;

/// `POST /connection-codes`: mints a one-time browser link (bearer only).
pub(super) const CONNECTION_CODES_PATH: &str = "/connection-codes";

/// How a request proved it may use the gateway.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Access {
    /// Local auth is off (an embedding without a token, such as tests).
    AuthDisabled,
    /// A static UI asset (script, style, image), public by design.
    PublicAsset,
    /// `Authorization: Bearer <token>`.
    Bearer,
    /// The session cookie a redeemed connection code set.
    BrowserSession,
    /// `Authorization: Bearer bdt_…`: a paired device's own token.
    DeviceToken,
    /// A valid signature for this one message-file URL.
    SignedResource,
}

impl Access {
    /// Responses to these requests get `signed_url`s.
    pub(super) fn receives_signed_urls(self) -> bool {
        matches!(
            self,
            Self::AuthDisabled | Self::Bearer | Self::BrowserSession | Self::DeviceToken
        )
    }
}

/// A granted request: its credential and the key set it was checked with.
pub(super) struct Grant {
    pub(super) access: Access,
    pub(super) keys: KeySet,
}

/// The outcome of [`GatewaySecurity::authorize`].
pub(super) enum Admission {
    /// Route the request with this grant.
    Granted(Grant),
    /// Answer without routing (connection page, code redemption).
    Respond(Response),
}

/// Why a request has no usable credential.
pub(super) enum Denial {
    Unconfigured,
    Missing,
    /// A session cookie request without the Butler page's Origin.
    OriginRequired,
    /// A session cookie request another origin of the site sent.
    ForeignSite,
}

impl From<Denial> for HttpError {
    fn from(denial: Denial) -> Self {
        match denial {
            Denial::Unconfigured => HttpError::public(
                503,
                "local_auth_unconfigured",
                "Butler App local auth is not configured.",
            ),
            Denial::Missing => HttpError::public(
                401,
                "local_auth_required",
                "Butler App local auth is required.",
            ),
            Denial::OriginRequired => HttpError::public(
                403,
                "origin_required",
                "Browser requests must come from the Butler page.",
            ),
            Denial::ForeignSite => HttpError::public(
                403,
                "cross_site_session",
                "This browser session only answers the Butler page.",
            ),
        }
    }
}

/// Host/Origin policy, credentials and signing for one gateway.
pub(super) struct GatewaySecurity {
    auth: LocalAuthConfig,
    /// The local admin credential Settings → Security requires.
    admin: Option<Arc<str>>,
    local_addr: Option<SocketAddr>,
    dev_origins: Option<String>,
    ttl_seconds: u64,
    shutdown: CancellationToken,
    policy: RwLock<Arc<RequestPolicy>>,
    keyed: RwLock<Arc<Keyed>>,
}

/// What [`GatewaySecurity::new`] is built from.
pub(super) struct SecurityConfig {
    pub(super) auth: LocalAuthConfig,
    pub(super) admin: Option<String>,
    pub(super) local_addr: Option<SocketAddr>,
    pub(super) allowed_hosts: Vec<String>,
    pub(super) dev_origins: Option<String>,
    pub(super) signed_url_ttl: Duration,
    pub(super) shutdown: CancellationToken,
}

impl GatewaySecurity {
    pub(super) fn new(config: SecurityConfig) -> Self {
        let SecurityConfig {
            auth,
            admin,
            local_addr,
            allowed_hosts,
            dev_origins,
            signed_url_ttl,
            shutdown,
        } = config;
        if let Some(secret) = auth.token() {
            butler_log::register_secret(&secret);
        }
        if let Some(secret) = &admin {
            butler_log::register_secret(secret);
        }
        let ttl_seconds = signed_url_ttl.as_secs().max(1);
        let keyed = Keyed::derive(
            auth.token(),
            local_addr.map_or(0, |addr| addr.port()),
            ttl_seconds,
            &shutdown,
        );
        let policy = RequestPolicy::new(local_addr, &allowed_hosts, dev_origins.as_deref(), &[]);
        Self {
            auth,
            admin: admin
                .map(|secret| secret.trim().to_owned())
                .filter(|secret| !secret.is_empty())
                .map(Arc::from),
            local_addr,
            dev_origins,
            ttl_seconds,
            shutdown,
            policy: RwLock::new(Arc::new(policy)),
            keyed: RwLock::new(Arc::new(keyed)),
        }
    }

    /// Host check, then the connect form's Fetch Metadata and Origin checks.
    pub(super) fn admit(
        &self,
        method: &Method,
        path: &str,
        headers: &HeaderMap,
        local_socket: bool,
    ) -> Result<RequestOrigin, HttpError> {
        let policy = self.policy.read().clone();
        if !local_socket {
            policy.check_host(headers)?;
        }
        if *method == Method::POST && path == CONNECT_PATH {
            fetch_metadata::connect_post_site(headers)?;
        }
        policy.classify_origin(headers)
    }

    /// Renders an HTTP error as the connection page for an HTML form
    /// navigation. Fetch/XHR requests continue to receive JSON errors.
    pub(super) fn connect_error_response(error: &HttpError) -> Response {
        let status = error.status();
        let page = match error {
            HttpError::Public { code, .. } if code == "pairing_rejected" => ConnectPage::Declined,
            HttpError::Public { code, .. } if code == "pairing_expired" => ConnectPage::Expired,
            _ => match status {
                StatusCode::UNAUTHORIZED => ConnectPage::Rejected,
                StatusCode::FORBIDDEN => ConnectPage::RequestDenied,
                StatusCode::TOO_MANY_REQUESTS => ConnectPage::RateLimited,
                _ => ConnectPage::Failed,
            },
        };
        let mut response = page.response_with_status(status);
        if let HttpError::RateLimited { retry_after } = error {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(*retry_after));
        }
        response
    }

    /// Check proposed trusted hosts against the stored content listener.
    pub(super) fn validate_content_origin(
        &self,
        content_addr: Option<SocketAddr>,
        allowed_hosts: &[String],
    ) -> std::io::Result<()> {
        RequestPolicy::validate_content_origin(
            self.local_addr,
            content_addr,
            allowed_hosts,
            self.dev_origins.as_deref(),
        )
    }

    /// Answers `allowed_hosts` and the LAN authorities from now on.
    pub(super) fn set_hosts(&self, allowed_hosts: &[String], lan_authorities: &[String]) {
        let policy = RequestPolicy::new(
            self.local_addr,
            allowed_hosts,
            self.dev_origins.as_deref(),
            lan_authorities,
        );
        *self.policy.write() = Arc::new(policy);
    }

    /// Whether the request carries the local admin credential (none
    /// configured: never).
    pub(super) fn is_admin(&self, headers: &HeaderMap) -> bool {
        let Some(admin) = self.admin.as_deref() else {
            return false;
        };
        let mut values = headers.get_all(ADMIN_CREDENTIAL_HEADER).iter();
        match (values.next(), values.next()) {
            (Some(value), None) => {
                constant_time_eq(value.as_bytes().trim_ascii(), admin.as_bytes())
            }
            _ => false,
        }
    }

    /// The local admin credential, when one is configured.
    pub(super) fn admin(&self) -> Option<Arc<str>> {
        self.admin.clone()
    }

    /// The loopback listener's port.
    pub(super) fn port(&self) -> Option<u16> {
        self.local_addr.map(|address| address.port())
    }

    /// The current token (the connection code), when there is one.
    pub(super) fn token(&self) -> Option<Arc<str>> {
        self.keyed.read().token.clone()
    }

    /// Makes `token` the only credential from now on: the old token, its
    /// signed URLs, browser sessions and pending connection codes stop
    /// working. Returns the old token's live-stream closer, to cancel once
    /// those streams got the rotation event; `None` when there is no token
    /// to replace.
    pub(super) fn rotate(&self, token: &str) -> Option<CancellationToken> {
        butler_log::register_secret(token);
        let mut keyed = self.keyed.write();
        if keyed.token.is_none() || !self.auth.replace_token(token) {
            return None;
        }
        let next = Keyed::derive(
            Some(Arc::from(token)),
            self.port().unwrap_or_default(),
            self.ttl_seconds,
            &self.shutdown,
        );
        let previous = std::mem::replace(&mut *keyed, Arc::new(next));
        Some(previous.streams.clone())
    }

    pub(super) fn sessions(&self) -> Option<Arc<Keyed>> {
        let keyed = self.keyed.read().clone();
        keyed.sessions.as_ref()?;
        Some(keyed)
    }

    /// Decides the request's credential, or answers it directly.
    pub(super) fn authorize(
        &self,
        request: &Request<Body>,
        origin: &RequestOrigin,
        device: Option<&DeviceAuth>,
    ) -> Result<Admission, HttpError> {
        let (method, uri, headers) = (request.method(), request.uri(), request.headers());
        let now = SystemTime::now();
        let keyed = self.keyed.read().clone();
        let grant = |access| {
            Admission::Granted(Grant {
                access,
                keys: KeySet(
                    keyed.clone(),
                    if matches!(access, Access::BrowserSession | Access::DeviceToken) {
                        device.map(|device| device.closed.clone())
                    } else {
                        None
                    },
                ),
            })
        };
        if static_ui::is_public_asset(method, uri.path()) {
            return Ok(grant(Access::PublicAsset));
        }
        let request = CredentialRequest {
            method,
            uri,
            headers,
            origin,
            now,
            ui_page: super::router::serves_ui(request),
        };
        match self.credential(&keyed, &request, device) {
            Ok(access) => Ok(grant(access)),
            // A navigation without a usable session (none, or one another
            // local page's link carried) gets the connection-code screen.
            Err(Denial::Missing | Denial::ForeignSite)
                if *method == Method::GET && static_ui::accepts_html(headers) =>
            {
                Ok(Admission::Respond(ConnectPage::SessionRequired.response()))
            }
            Err(denial) => Err(denial.into()),
        }
    }

    fn credential(
        &self,
        keyed: &Keyed,
        request: &CredentialRequest<'_>,
        device: Option<&DeviceAuth>,
    ) -> Result<Access, Denial> {
        if !self.auth.required {
            return Ok(Access::AuthDisabled);
        }
        let token = keyed.token.as_deref().ok_or(Denial::Unconfigured)?;
        let CredentialRequest {
            method,
            uri,
            headers,
            origin,
            now,
            ui_page,
        } = *request;
        if auth::bearer_matches(headers, token) {
            return Ok(Access::Bearer);
        }
        if device.is_some_and(|device| device.token) {
            return Ok(Access::DeviceToken);
        }
        let session_refusal = if device.is_some_and(|device| !device.token) {
            match fetch_metadata::session_use(fetch_metadata::SessionRequest {
                method,
                headers,
                origin_allowed: origin.allowed().is_some(),
                loopback_host: request_policy::is_loopback_host(headers),
                ui_page,
            }) {
                Ok(()) => return Ok(Access::BrowserSession),
                Err(refusal) => Some(refusal),
            }
        } else {
            None
        };
        // A signature is its own credential, whatever cookie comes with it.
        let signed = *method == Method::GET
            && keyed
                .signer
                .as_ref()
                .is_some_and(|signer| signer.verify(uri.path(), uri.query(), unix_seconds(now)));
        if signed {
            return Ok(Access::SignedResource);
        }
        Err(match session_refusal {
            Some(SessionRefusal::ForeignSite) => Denial::ForeignSite,
            Some(SessionRefusal::OriginRequired) => Denial::OriginRequired,
            None => Denial::Missing,
        })
    }

    /// `POST /connection-codes`: a one-time link for `butler open`.
    pub(super) fn mint_connection_code(
        &self,
        grant: &Grant,
        headers: &HeaderMap,
    ) -> Result<Response, HttpError> {
        if !matches!(grant.access, Access::Bearer | Access::AuthDisabled) {
            return Err(HttpError::public(
                403,
                "bearer_token_required",
                "Connection codes are issued to the local token only.",
            ));
        }
        let sessions = grant.keys.0.sessions.as_ref().ok_or(Denial::Unconfigured)?;
        let authority = headers
            .get(header::HOST)
            .and_then(|value| value.to_str().ok())
            .ok_or(Denial::Missing)?;
        json(
            StatusCode::CREATED,
            ApiEnvelope {
                protocol_version: APP_PROTOCOL_VERSION,
                data: sessions.mint(authority, SystemTime::now()),
            },
        )
    }
}

/// The request facts a credential is judged on.
#[derive(Clone, Copy)]
struct CredentialRequest<'a> {
    method: &'a Method,
    uri: &'a Uri,
    headers: &'a HeaderMap,
    origin: &'a RequestOrigin,
    now: SystemTime,
    ui_page: bool,
}

fn unix_seconds(time: SystemTime) -> u64 {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}
