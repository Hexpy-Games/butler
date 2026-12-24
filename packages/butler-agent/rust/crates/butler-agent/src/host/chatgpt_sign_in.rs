//! One sign-in attempt, shared by the App flow table and the CLI.
use super::oauth_callback::{self, Callback, CallbackPages, CallbackSpec, respond};
use butler_models::models::{
    ModelConfiguration,
    chatgpt::{self, SignInAttempt, SignInKind, SignInOutcome},
};
use butler_platform::local_socket::{self, LocalListener};
use std::{path::PathBuf, sync::Arc};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpListener,
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;

/// The one callback port registered for the legacy client.
const LEGACY_CALLBACK_PORT: &str = "1455";

pub(crate) const SPEC: CallbackSpec = CallbackSpec {
    path: "/auth/callback",
    port_env: "BUTLER_CHATGPT_OAUTH_PORT",
    pages: CallbackPages {
        success: "Signed in to ChatGPT. You can close this tab and return to Butler.",
        declined: "Sign-in was declined. You can close this tab.",
        failed: "Sign-in failed. Return to Butler to try again.",
        cancelled: "This sign-in was cancelled in Butler.",
        not_pending: "This is not the pending sign-in.",
    },
};
enum Listener {
    Tcp(TcpListener),
    Local(LocalListener),
}

trait CallbackIo: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> CallbackIo for T {}

type CallbackStream = Box<dyn CallbackIo>;

pub(crate) struct Attempt {
    listener: Listener,
    secrets: SignInAttempt,
    pub redirect_uri: String,
    pub auth_url: String,
    pub callback_port: Option<u16>,
    pub callback_socket: bool,
}
impl Attempt {
    pub(crate) async fn start(
        configuration: &ModelConfiguration,
        kind: SignInKind,
        redirect_port: Option<u16>,
        socket_path: Option<PathBuf>,
    ) -> Result<Self, String> {
        if kind == SignInKind::Legacy
            && (redirect_port.is_some() || butler_models::models::sealed::is_enabled())
        {
            return Err("legacy_sign_in_unavailable".into());
        }
        let secrets = configuration
            .chatgpt_prepare(kind)
            .await
            .map_err(flow_error)?;
        let callback_socket = socket_path.is_some();
        let (listener, redirect_uri, callback_port) = if let Some(path) = socket_path {
            let port = redirect_port.ok_or("invalid_request")?;
            let listener = tokio::task::spawn_blocking(move || local_socket::bind(&path))
                .await
                .map_err(|_| "oauth_callback_unavailable".to_owned())?
                .map_err(|error| error.to_string())?;
            (
                Listener::Local(listener),
                format!("http://127.0.0.1:{port}{}", SPEC.path),
                None,
            )
        } else {
            let (listener, uri, port) = bind_tcp(configuration, kind, redirect_port).await?;
            (Listener::Tcp(listener), uri, port)
        };
        let auth_url = chatgpt::authorize::url(&secrets, &redirect_uri)
            .map_err(str::to_owned)?
            .to_string();
        Ok(Self {
            listener,
            secrets,
            redirect_uri,
            auth_url,
            callback_port,
            callback_socket,
        })
    }
    pub(crate) async fn run(
        self,
        configuration: Arc<ModelConfiguration>,
        stop: CancellationToken,
        completing: impl FnOnce() -> bool,
    ) -> Result<SignInOutcome, String> {
        let exchanged = tokio::select! {
            result = self.exchange(&configuration) => result,
            () = tokio::time::sleep(std::time::Duration::from_mins(5)) => Err("oauth_timeout".into()),
            () = stop.cancelled() => return Err("oauth_cancelled".into()),
        };
        let (registration, mut stream) = exchanged?;
        if !completing() {
            respond(&mut stream, 409, SPEC.pages.cancelled).await;
            return Err("oauth_cancelled".into());
        }
        let outcome = configuration.chatgpt_save(registration).await;
        match outcome {
            Ok(outcome) => {
                let configuration = configuration.clone();
                tokio::spawn(async move {
                    let _ = configuration.chatgpt_models().await;
                });
                respond(&mut stream, 200, SPEC.pages.success).await;
                Ok(outcome)
            }
            Err(code) => {
                respond(&mut stream, 500, SPEC.pages.failed).await;
                Err(flow_error(code))
            }
        }
    }
    async fn exchange(
        &self,
        configuration: &ModelConfiguration,
    ) -> Result<(serde_json::Value, CallbackStream), String> {
        let (code, params, mut stream) = self.wait_for_code().await?;
        match configuration
            .chatgpt_exchange(&self.secrets, &params, &code, &self.redirect_uri)
            .await
        {
            Ok(registration) => Ok((registration, stream)),
            Err(code) => {
                respond(&mut stream, 500, SPEC.pages.failed).await;
                Err(flow_error(code))
            }
        }
    }
    async fn wait_for_code(
        &self,
    ) -> Result<
        (
            String,
            std::collections::BTreeMap<String, String>,
            CallbackStream,
        ),
        String,
    > {
        let mut reads = JoinSet::new();
        loop {
            tokio::select! {
                accepted = async {
                    match &self.listener {
                        Listener::Tcp(listener) => listener.accept().await.map(|(stream, _)| Box::new(stream) as CallbackStream),
                        Listener::Local(listener) => local_socket::accept(listener).await.map(|stream| Box::new(stream) as CallbackStream),
                    }
                } => {
                    let stream = accepted.map_err(|_| "oauth_callback_unavailable".to_owned())?;
                    if reads.len() < 16 { reads.spawn(read_one(stream, self.redirect_uri.clone(), self.secrets.state.clone())); }
                }
                Some(read) = reads.join_next() => match read {
                    Ok((Callback::Code { code, params }, stream)) => return Ok((code, params, stream)),
                    Ok((Callback::Denied { .. }, _)) => return Err("oauth_denied".into()),
                    _ => {},
                },
            }
        }
    }
}
async fn read_one<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    redirect: String,
    state: String,
) -> (Callback, S) {
    let callback = oauth_callback::read_callback(&mut stream, &redirect, SPEC, &state).await;
    (callback, stream)
}

async fn bind_tcp(
    configuration: &ModelConfiguration,
    kind: SignInKind,
    redirect_port: Option<u16>,
) -> Result<(TcpListener, String, Option<u16>), String> {
    let (port, host) = configuration.chatgpt_callback_environment();
    let port = if kind == SignInKind::Legacy {
        port.or(Some(LEGACY_CALLBACK_PORT))
    } else {
        port
    };
    let bound = if redirect_port.is_some() || butler_models::models::sealed::is_enabled() {
        oauth_callback::bind_with_environment(
            SPEC,
            if redirect_port.is_some() { None } else { port },
            Some("127.0.0.1"),
        )
        .await
    } else if port.is_none() && host.is_none() {
        oauth_callback::bind(SPEC).await
    } else {
        oauth_callback::bind_with_environment(SPEC, port, host).await
    };
    let (listener, bound_uri) = bound.map_err(|error| match error {
        oauth_callback::CallbackBindError::PortInvalid => "oauth_callback_port_invalid".to_owned(),
        oauth_callback::CallbackBindError::PortUnavailable => {
            "oauth_callback_port_unavailable".to_owned()
        }
    })?;
    let callback_port = match redirect_port {
        Some(_) => Some(
            listener
                .local_addr()
                .map_err(|_| "oauth_callback_port_unavailable".to_owned())?
                .port(),
        ),
        None => None,
    };
    let redirect_uri =
        redirect_port.map_or(bound_uri, |p| format!("http://127.0.0.1:{p}{}", SPEC.path));
    // The legacy client registered its redirect with this host name.
    let redirect_uri = if kind == SignInKind::Legacy {
        redirect_uri.replacen("//127.0.0.1:", "//localhost:", 1)
    } else {
        redirect_uri
    };
    Ok((listener, redirect_uri, callback_port))
}

fn flow_error(code: &str) -> String {
    match code {
        "chatgpt_host_unreadable" => "oauth_host_unreadable",
        "chatgpt_store_unreadable" | "chatgpt_auth_dir_invalid" => "oauth_profile_write_failed",
        code => code,
    }
    .to_owned()
}
