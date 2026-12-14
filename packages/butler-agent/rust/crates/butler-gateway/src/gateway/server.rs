//! Starting and stopping the gateway listener.

use std::{net::SocketAddr, sync::Arc};

use tokio::{net::TcpListener, task::JoinHandle};
use tokio_util::sync::CancellationToken;

use super::{
    GatewayApplication, GatewaySecurityStore, InProcessGateway, LocalAuthConfig, RemoteSocket, http,
};
use butler_platform::local_socket;

/// Listener configuration for [`serve_gateway`].
pub struct GatewayConfig {
    /// Version embedded in the running agent build.
    pub agent_version: String,
    /// The local bearer token; it also keys signed URLs and browser sessions.
    pub local_auth: LocalAuthConfig,
    /// `BUTLER_APP_DEV_ORIGIN`: extra renderer origins (comma-separated,
    /// compared as raw strings), allowed only when set.
    pub dev_cors_origin: Option<String>,
    /// Extra Host names the gateway answers besides loopback (`name` or
    /// `name:port`); their `http`/`https` origins are allowed too.
    pub allowed_hosts: Vec<String>,
    pub content_hosts: Vec<String>,
    /// Preferred content listener port; absent uses the main port plus one.
    pub content_port: Option<u16>,
    pub output_data: Option<std::path::PathBuf>,
    /// Read-only native browser source dependencies.
    pub browser_import: butler_platform::browser_transfer::ImportDependencies,
    /// Settings → Security: also listen on the machine's LAN addresses (same
    /// port) and answer their Host names.
    pub remote_access_enabled: bool,
    /// The local admin credential: Settings → Security answers only a
    /// loopback client that also sends it in [`ADMIN_CREDENTIAL_HEADER`].
    /// Without one, Settings → Security refuses everyone.
    ///
    /// [`ADMIN_CREDENTIAL_HEADER`]: super::ADMIN_CREDENTIAL_HEADER
    pub admin_credential: Option<String>,
    /// The host side of Settings → Security. Without one, exposure changes
    /// live in memory only and the connection code cannot rotate.
    pub security_store: Option<Arc<dyn GatewaySecurityStore>>,
    pub tunnel: Option<Arc<dyn super::GatewayTunnelPort>>,
    /// Lifetime of the signed message-file URLs in JSON responses.
    pub signed_url_ttl: std::time::Duration,
    pub message_rate_limit_max: u64,
    pub message_rate_limit_window: std::time::Duration,
    /// Site icon cache, normally BUTLER_DATA/cache/favicons.
    pub favicon_cache_root: Option<std::path::PathBuf>,
    pub static_ui_root: Option<std::path::PathBuf>,
    /// Butler's own headless browser, used while no App is attached. `None`
    /// turns it off (calls without an App answer `no_browser`).
    pub headless_browser: Option<HeadlessBrowserConfig>,
    /// Remote mode: serve the API on this socket file; `None` in normal mode.
    pub remote_socket: Option<RemoteSocket>,
    /// The agent's background commands; kept across gateway restarts.
    pub background_commands: Arc<butler_runtime::background_commands::BackgroundCommands>,
}

/// Where the headless browser keeps its throwaway profile and its pinned
/// Chrome for Testing install.
#[derive(Clone, Debug)]
pub struct HeadlessBrowserConfig {
    /// Profile and log directory (emptied when the browser is reaped).
    pub root: std::path::PathBuf,
    pub install: butler_runtime::browser::InstallSource,
    /// On at start (Settings → Security changes it while running).
    pub enabled: bool,
    /// The installed App's Electron, run without a window, serves before
    /// the headless browser when it can start (same switch).
    pub app_host: butler_runtime::browser::AppHostSource,
    /// The hidden App host's profiles and log.
    pub app_host_root: std::path::PathBuf,
}

impl Default for GatewayConfig {
    fn default() -> Self {
        Self {
            agent_version: String::new(),
            local_auth: LocalAuthConfig::default(),
            dev_cors_origin: None,
            allowed_hosts: Vec::new(),
            content_hosts: Vec::new(),
            content_port: None,
            output_data: None,
            browser_import: Default::default(),
            remote_access_enabled: false,
            admin_credential: None,
            security_store: None,
            tunnel: None,
            signed_url_ttl: std::time::Duration::from_secs(600),
            message_rate_limit_max: 60,
            message_rate_limit_window: std::time::Duration::from_secs(60),
            static_ui_root: None,
            favicon_cache_root: None,
            headless_browser: None,
            remote_socket: None,
            background_commands: Arc::default(),
        }
    }
}

pub struct GatewayServer {
    local_addr: Option<SocketAddr>,
    content_addr: Option<SocketAddr>,
    shutdown: CancellationToken,
    in_process: InProcessGateway,
    task: Option<JoinHandle<std::io::Result<()>>>,
}

impl GatewayServer {
    /// The loopback (primary) listener's address.
    pub fn local_addr(&self) -> Option<SocketAddr> {
        self.local_addr
    }

    /// The bound content listener, including any ephemeral fallback.
    pub fn content_addr(&self) -> Option<SocketAddr> {
        self.content_addr
    }

    pub fn in_process(&self) -> InProcessGateway {
        self.in_process.clone()
    }

    /// Refuse new HTTP work without closing application storage or waiting for handlers.
    pub fn stop_accepting(&self) {
        self.shutdown.cancel();
    }

    /// Stop admission, terminate live streams, and wait for the listener task.
    /// LAN listeners stop with it.
    pub async fn close(mut self) -> std::io::Result<()> {
        self.shutdown.cancel();
        let Some(task) = self.task.take() else {
            return Ok(());
        };
        task.await.map_err(std::io::Error::other)?
    }
}

impl Drop for GatewayServer {
    fn drop(&mut self) {
        // Normal shutdown awaits `close`; partial initialization still stops
        // admission and streams instead of leaving a detached serving task.
        self.shutdown.cancel();
    }
}

/// Serves `listener` (the loopback listener), and the LAN listeners when
/// remote access is enabled.
pub async fn serve_gateway(
    listener: Option<TcpListener>,
    application: Arc<dyn GatewayApplication>,
    mut config: GatewayConfig,
) -> std::io::Result<GatewayServer> {
    validate_content_hosts(&mut config)?;
    let local_addr = listener.as_ref().map(TcpListener::local_addr).transpose()?;
    let content_listener = match local_addr {
        Some(address) => Some(bind_content(address, config.content_port).await?),
        None => None,
    };
    let local_listener = match config.remote_socket.clone() {
        Some(socket) => {
            let path = socket.path.clone();
            let listener = tokio::task::spawn_blocking(move || local_socket::bind(&path))
                .await
                .map_err(std::io::Error::other)??;
            Some((listener, socket))
        }
        None => None,
    };
    let content_addr = content_listener
        .as_ref()
        .map(TcpListener::local_addr)
        .transpose()?;
    http::RequestPolicy::validate_content_origin(
        local_addr,
        content_addr,
        &config.allowed_hosts,
        config.dev_cors_origin.as_deref(),
    )?;
    let shutdown = CancellationToken::new();
    let state = match http::prepare(
        application,
        config,
        shutdown.clone(),
        local_addr,
        content_addr,
    )
    .await
    {
        Ok(state) => state,
        Err(error) => {
            shutdown.cancel();
            return Err(error);
        }
    };
    let in_process = InProcessGateway::new(state.clone(), shutdown.clone());
    let task = http::serve(
        http::Listeners {
            main: listener,
            content: content_listener,
            local: local_listener,
        },
        state,
        shutdown.clone(),
        in_process.clone(),
    );
    Ok(GatewayServer {
        local_addr,
        content_addr,
        shutdown,
        in_process,
        task: Some(task),
    })
}

fn validate_content_hosts(config: &mut GatewayConfig) -> std::io::Result<()> {
    config.content_hosts = config
        .content_hosts
        .iter()
        .map(|host| {
            super::normalize_allowed_host(host)
                .map_err(|_| std::io::Error::other("invalid content host"))
        })
        .collect::<Result<_, _>>()?;
    let api_hosts: Vec<_> = config
        .allowed_hosts
        .iter()
        .filter_map(|host| super::normalize_allowed_host(host).ok())
        .collect();
    if config
        .content_hosts
        .iter()
        .any(|host| api_hosts.contains(host))
    {
        return Err(std::io::Error::other(
            "content host must use a separate origin",
        ));
    }
    Ok(())
}

/// Keep the main listener's interface even when its adjacent port is unavailable.
async fn bind_content(primary: SocketAddr, preferred: Option<u16>) -> std::io::Result<TcpListener> {
    let preferred = preferred.or_else(|| primary.port().checked_add(1));
    let error_kind = if let Some(port) = preferred {
        match TcpListener::bind(SocketAddr::new(primary.ip(), port)).await {
            Ok(listener) => return Ok(listener),
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::AddrInUse | std::io::ErrorKind::PermissionDenied
                ) =>
            {
                error.kind()
            }
            Err(error) => return Err(error),
        }
    } else {
        std::io::ErrorKind::InvalidInput
    };
    let listener = TcpListener::bind(SocketAddr::new(primary.ip(), 0)).await?;
    let bound = listener.local_addr()?;
    butler_core::diagnostic!(
        "[gateway] content port fallback: kind={error_kind:?} preferred_port={} bound_port={}",
        preferred.map_or(u32::from(primary.port()) + 1, u32::from),
        bound.port()
    );
    Ok(listener)
}
