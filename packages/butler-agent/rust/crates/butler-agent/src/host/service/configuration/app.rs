//! Source App gateway startup facts; HTTP and process ownership remain with the host.

use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Duration,
};

use serde::Deserialize;
use serde_json::Value;

use butler_core::json::number_from_string;
use butler_core::public_text::trim_js_whitespace;
use butler_gateway::gateway::{GatewayConfig, LocalAuthConfig, RemoteSocket, SocketActivity};

use crate::host::online::online_enabled;

use super::local_credentials::{CredentialFiles, LocalCredentialError, LocalCredentials};

const MAX_SIGNED_URL_TTL_SECONDS: u64 = 600;

pub(crate) struct AppServiceConfiguration {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) db_path: PathBuf,
    pub(crate) db_configured: bool,
    pub(crate) enabled: bool,
    pub(crate) folder_selection_secret: Option<String>,
    gateway: GatewayConfig,
    butler_account_enabled: bool,
    content_port: Result<Option<u16>, String>,
    /// Why the token or the folder secret is unavailable; the gateway then
    /// refuses every client (`local_auth_unconfigured`).
    credential_errors: Vec<LocalCredentialError>,
}

/// The typed part of `gateways/app.json` `config`. Each field is read on
/// its own, so one malformed field does not discard the others.
#[derive(Default)]
struct TypedGatewaySettings {
    /// `allowedHosts`: extra Host names (`name` or `name:port`) the gateway
    /// answers besides loopback. A list that is not all strings is ignored
    /// as a whole.
    allowed_hosts: Vec<String>,
    content_hosts: Vec<String>,
    /// `remoteAccessEnabled`: also listen on the LAN (Settings → Security).
    remote_access_enabled: bool,
    /// `butlerAccountEnabled`: the Butler account and the online services built on it; see `host::online`.
    butler_account_enabled: bool,
    /// `headlessBrowser`: Chrome fallback on or off; absent
    /// means on, including when the App launched the Agent.
    headless_browser: Option<bool>,
}

impl TypedGatewaySettings {
    fn read(data_root: &Path, config: Option<&Value>) -> Self {
        let Some(config) = config else {
            return Self {
                butler_account_enabled: online_enabled(data_root, None),
                ..Self::default()
            };
        };
        Self {
            allowed_hosts: config
                .get("allowedHosts")
                .and_then(|value| Vec::<String>::deserialize(value).ok())
                .unwrap_or_default(),
            content_hosts: config
                .get("contentHosts")
                .and_then(|v| Vec::<String>::deserialize(v).ok())
                .unwrap_or_default(),
            remote_access_enabled: config
                .get("remoteAccessEnabled")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            butler_account_enabled: online_enabled(
                data_root,
                config.get("butlerAccountEnabled").and_then(Value::as_bool),
            ),
            headless_browser: config.get("headlessBrowser").and_then(Value::as_bool),
        }
    }
}

/// Facts captured by the process that cannot safely change with an App-only
/// listener restart because the App runtime owners are already constructed.
pub(crate) struct AppCapturedDependencies {
    db_path: PathBuf,
    folder_selection_secret: Option<String>,
    /// The process's token: every gateway it starts shares it, so a rotated
    /// connection code (which rewrites the token file too) still matches.
    local_auth: LocalAuthConfig,
}

impl AppCapturedDependencies {
    pub(crate) fn capture(configuration: &AppServiceConfiguration) -> Self {
        Self {
            db_path: configuration.db_path.clone(),
            folder_selection_secret: configuration.folder_selection_secret.clone(),
            local_auth: configuration.gateway.local_auth.clone(),
        }
    }

    pub(crate) fn matches(&self, configuration: &AppServiceConfiguration) -> bool {
        let local_auth = &configuration.gateway.local_auth;
        self.db_path == configuration.db_path
            && self.folder_selection_secret == configuration.folder_selection_secret
            && self.local_auth.required == local_auth.required
            && self.local_auth.token() == local_auth.token()
    }

    /// The token the process's gateways use.
    pub(crate) fn local_auth(&self) -> LocalAuthConfig {
        self.local_auth.clone()
    }
}

impl AppServiceConfiguration {
    /// The App gateway facts of `data_root`; credential files are only read.
    pub(crate) fn capture(data_root: &Path) -> Self {
        Self::capture_with(data_root, CredentialFiles::ReadOnly)
    }

    /// The same, creating missing credential files when `files` allows.
    pub(crate) fn capture_with(data_root: &Path, files: CredentialFiles) -> Self {
        let settings = fs::read(data_root.join(butler_platform::data_paths::GATEWAY_CONFIG))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .unwrap_or(Value::Null);
        let config = settings.get("config").filter(|value| value.is_object());
        let enabled = env::var("BUTLER_APP_BUNDLED_SUPERVISOR").as_deref() == Ok("1")
            || settings
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(true);
        let host = env_trimmed("BUTLER_APP_SERVER_HOST")
            .or_else(|| {
                config
                    .and_then(|value| trimmed_string(value.get("host")))
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| "127.0.0.1".to_owned());
        let env_port = env::var("BUTLER_APP_SERVER_PORT").ok();
        let content_port = content_port();
        let cli_port = argv_port();
        let harness_port = env_port.is_some() || cli_port.is_some();
        let port = normalize_port(
            env_port
                .as_deref()
                .map(number_from_string)
                .or(cli_port)
                .or_else(|| config.and_then(|value| number_value(value.get("port")))),
            harness_port,
        );
        let configured_db = env_trimmed("BUTLER_APP_SERVER_DB").or_else(|| {
            config
                .and_then(|value| trimmed_string(value.get("dbPath")))
                .map(str::to_owned)
        });
        let db_configured = configured_db.is_some();
        let db_path = configured_db
            .map(PathBuf::from)
            .unwrap_or_else(|| data_root.join(butler_platform::data_paths::APP_DB));
        // Local auth is enforced whoever started the agent: the token (and
        // the folder secret) belong to the data folder.
        let LocalCredentials {
            token,
            folder_secret,
            admin,
        } = LocalCredentials::load(data_root, files);
        let mut credential_errors = Vec::new();
        let token = token.map_err(|error| credential_errors.push(error)).ok();
        let folder_secret = folder_secret
            .map_err(|error| credential_errors.push(error))
            .ok();
        let settings = TypedGatewaySettings::read(data_root, config);
        let mut configuration = Self {
            butler_account_enabled: settings.butler_account_enabled,
            host,
            port,
            db_path,
            db_configured,
            enabled,
            folder_selection_secret: folder_secret,
            gateway: {
                let headless =
                    super::headless_browser::headless_browser(data_root, settings.headless_browser);
                let mut gateway =
                    gateway_config(LocalAuthConfig::required(token), settings, admin.ok());
                gateway.headless_browser = headless;
                gateway.content_port = content_port.as_ref().ok().copied().flatten();
                gateway
            },
            credential_errors,
            content_port,
        };
        apply_remote(&mut configuration, data_root);
        configuration
    }

    pub(crate) fn validate(&self) -> Result<(), butler_turn::btcc::BtccError> {
        self.content_port.as_ref().map(|_| ()).map_err(|message| {
            butler_turn::btcc::BtccError::relayed("app_configuration_invalid", message.clone())
        })
    }

    /// Refresh only authority after binding; keep the reserved address and DB.
    pub(super) fn initialize_credentials(&mut self, data_root: &Path, files: CredentialFiles) {
        let refreshed = Self::capture_with(data_root, files);
        self.folder_selection_secret = refreshed.folder_selection_secret;
        self.gateway.local_auth = refreshed.gateway.local_auth;
        self.gateway.admin_credential = refreshed.gateway.admin_credential;
        self.credential_errors = refreshed.credential_errors;
    }

    /// Port zero has no usable URL until the harness listener is bound.
    pub(crate) fn server_url(&self) -> Option<String> {
        (!self.host.is_empty() && self.port > 0)
            .then(|| format!("http://{}:{}", self.host, self.port))
    }

    /// Why the data folder's gateway token or folder secret could not be
    /// read or created (empty when both are available).
    pub(crate) fn credential_errors(&self) -> &[LocalCredentialError] {
        &self.credential_errors
    }

    /// `config.allowedHosts`: extra host names (tunnels, reverse proxies).
    pub(crate) fn allowed_hosts(&self) -> &[String] {
        &self.gateway.allowed_hosts
    }

    /// `config.remoteAccessEnabled`: also listen on the LAN.
    pub(crate) fn remote_access_enabled(&self) -> bool {
        self.gateway.remote_access_enabled
    }

    pub(crate) fn remote_socket(&self) -> Option<&RemoteSocket> {
        self.gateway.remote_socket.as_ref()
    }

    pub(crate) fn butler_account_enabled(&self) -> bool {
        self.butler_account_enabled
    }

    pub(crate) fn gateway_config(&self) -> GatewayConfig {
        GatewayConfig {
            agent_version: self.gateway.agent_version.clone(),
            local_auth: self.gateway.local_auth.clone(),
            dev_cors_origin: self.gateway.dev_cors_origin.clone(),
            allowed_hosts: self.gateway.allowed_hosts.clone(),
            content_hosts: self.gateway.content_hosts.clone(),
            content_port: self.gateway.content_port,
            output_data: self.gateway.output_data.clone(),
            browser_import: self.gateway.browser_import.clone(),
            remote_access_enabled: self.gateway.remote_access_enabled,
            admin_credential: self.gateway.admin_credential.clone(),
            security_store: self.gateway.security_store.clone(),
            tunnel: self.gateway.tunnel.clone(),
            signed_url_ttl: self.gateway.signed_url_ttl,
            message_rate_limit_max: self.gateway.message_rate_limit_max,
            message_rate_limit_window: self.gateway.message_rate_limit_window,
            static_ui_root: self.gateway.static_ui_root.clone(),
            favicon_cache_root: self.gateway.favicon_cache_root.clone(),
            headless_browser: self.gateway.headless_browser.clone(),
            remote_socket: self.gateway.remote_socket.clone(),
            background_commands: self.gateway.background_commands.clone(),
        }
    }
}

pub(crate) fn remote_requested() -> bool {
    env::args_os().any(|arg| arg == "--remote")
}

fn apply_remote(config: &mut AppServiceConfiguration, data_root: &Path) {
    if !remote_requested() {
        return;
    }
    config.host = "127.0.0.1".to_owned();
    config.port = normalize_port(Some(0.0), true);
    config.gateway.headless_browser = None;
    config.gateway.remote_access_enabled = false;
    config.gateway.remote_socket = Some(remote_socket(data_root));
}

pub(crate) fn remote_socket_path(data_root: &Path) -> PathBuf {
    data_root.join("remote/agent.sock")
}

fn remote_socket(data_root: &Path) -> RemoteSocket {
    static SOCKET: OnceLock<RemoteSocket> = OnceLock::new();
    SOCKET
        .get_or_init(|| RemoteSocket {
            path: remote_socket_path(data_root),
            activity: Arc::new(SocketActivity::default()),
            idle: idle_timeout(),
        })
        .clone()
}

fn idle_timeout() -> Duration {
    Duration::from_secs(
        env::var("BUTLER_REMOTE_IDLE_SECONDS")
            .ok()
            .and_then(|value| value.trim().parse::<u64>().ok())
            .unwrap_or(300),
    )
}

fn env_trimmed(name: &str) -> Option<String> {
    env::var(name).ok().and_then(|value| {
        let value = trim_js_whitespace(&value);
        (!value.is_empty()).then(|| value.to_owned())
    })
}

fn trimmed_string(value: Option<&Value>) -> Option<&str> {
    let value = value?.as_str().map(trim_js_whitespace)?;
    (!value.is_empty()).then_some(value)
}

fn number_value(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(value) => value.as_f64().filter(|number| number.is_finite()),
        Value::String(value) if !trim_js_whitespace(value).is_empty() => {
            let number = number_from_string(value);
            number.is_finite().then_some(number)
        }
        _ => None,
    }
}

fn normalize_port(value: Option<f64>, harness_port: bool) -> u16 {
    match value {
        // Only harness overrides may request an OS-assigned port.
        Some(value)
            if value.is_finite()
                && ((harness_port && value == 0.0) || (1.0..=65_535.0).contains(&value)) =>
        {
            butler_core::json::saturating_u16(value)
        }
        _ => 18_765,
    }
}

fn argv_port() -> Option<f64> {
    env::args_os()
        .filter_map(|arg| arg.into_string().ok())
        .find_map(|arg| {
            arg.strip_prefix("--port=")
                .map(|tail| number_from_string(tail.split('=').next().unwrap_or("")))
        })
        .filter(|value| value.is_finite())
}

fn gateway_config(
    local_auth: LocalAuthConfig,
    settings: TypedGatewaySettings,
    admin_credential: Option<String>,
) -> GatewayConfig {
    let max = env::var("BUTLER_APP_SERVER_MESSAGE_RATE_LIMIT_MAX")
        .map(|value| number_from_string(&value))
        .unwrap_or(60.0);
    let window_ms = env::var("BUTLER_APP_SERVER_MESSAGE_RATE_LIMIT_WINDOW_MS")
        .map(|value| number_from_string(&value))
        .unwrap_or(60_000.0);
    GatewayConfig {
        agent_version: crate::host::build_info::current().version.to_owned(),
        local_auth,
        dev_cors_origin: env::var("BUTLER_APP_DEV_ORIGIN").ok(),
        allowed_hosts: settings
            .allowed_hosts
            .into_iter()
            .map(|name| trim_js_whitespace(&name).to_owned())
            .filter(|name| !name.is_empty())
            .collect(),
        content_hosts: settings.content_hosts,
        content_port: None,
        output_data: None,
        browser_import: Default::default(),
        remote_access_enabled: settings.remote_access_enabled,
        admin_credential,
        security_store: None,
        tunnel: None,
        signed_url_ttl: signed_url_ttl(),
        message_rate_limit_max: if max.is_finite() && max > 0.0 {
            butler_core::json::saturating_u64(max.ceil())
        } else {
            60
        },
        message_rate_limit_window: if window_ms.is_finite() && window_ms > 0.0 {
            Duration::try_from_secs_f64(window_ms / 1000.0).unwrap_or(Duration::MAX)
        } else {
            Duration::from_secs(60)
        },
        static_ui_root: None,
        favicon_cache_root: None,
        headless_browser: None,
        remote_socket: None,
        background_commands: Arc::default(),
    }
}

/// `BUTLER_APP_SIGNED_URL_TTL_SECONDS` may only shorten the 10-minute
/// lifetime of signed message-file URLs.
fn signed_url_ttl() -> Duration {
    let seconds = env::var("BUTLER_APP_SIGNED_URL_TTL_SECONDS")
        .map(|value| number_from_string(&value))
        .ok()
        .filter(|seconds| seconds.is_finite() && *seconds >= 1.0)
        .map_or(MAX_SIGNED_URL_TTL_SECONDS, |seconds| {
            butler_core::json::saturating_u64(seconds.floor()).min(MAX_SIGNED_URL_TTL_SECONDS)
        });
    Duration::from_secs(seconds)
}

fn content_port() -> Result<Option<u16>, String> {
    let value = match env::var("BUTLER_APP_CONTENT_PORT") {
        Ok(value) => value,
        Err(env::VarError::NotPresent) => return Ok(None),
        Err(env::VarError::NotUnicode(_)) => {
            return Err("BUTLER_APP_CONTENT_PORT must be a u16 port".to_owned());
        }
    };
    let value = trim_js_whitespace(&value);
    if value.is_empty() {
        return Ok(None);
    }
    value
        .parse::<u16>()
        .map(Some)
        .map_err(|_| "BUTLER_APP_CONTENT_PORT must be a u16 port".to_owned())
}
