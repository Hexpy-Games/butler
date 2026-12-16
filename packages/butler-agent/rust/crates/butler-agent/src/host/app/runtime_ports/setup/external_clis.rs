//! Status view and sign-in flow for external subscription CLIs.

use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, ChildStdout};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

use butler_gateway::gateway::{
    ApplicationFuture, ExternalCliLoginStatus, ExternalCliLoginView, ExternalCliStatus,
    ExternalCliView, ExternalClisView,
};
use butler_turn::btcc::{
    ExternalCliProbe, ExternalCliProbeStatus, cli_program, external_cli_label,
    external_cli_min_version, probe_external_cli, refresh_agy_models, refresh_cli_search_path,
};

const CLAUDE_ID: &str = "claude-subscription";
const AGY_ID: &str = "agy";

static AGY_REFRESHING: AtomicBool = AtomicBool::new(false);

const LOGIN_TIMEOUT: Duration = Duration::from_mins(5);

#[derive(Clone, Default)]
pub(super) struct ExternalClis {
    login: Arc<Mutex<Option<LoginFlow>>>,
}

struct LoginFlow {
    child: Child,
    auth_url: Arc<parking_lot::Mutex<Option<String>>>,
    reader: JoinHandle<()>,
    started_at: Instant,
}

impl LoginFlow {
    fn auth_url(&self) -> Option<String> {
        self.auth_url.lock().clone()
    }

    async fn kill(mut self) {
        self.reader.abort();
        let _ = self.child.kill().await;
        let _ = self.child.wait().await;
    }
}

impl Drop for LoginFlow {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

impl ExternalClis {
    pub(super) fn view(&self) -> ApplicationFuture<ExternalClisView> {
        let this = self.clone();
        Box::pin(async move { Ok(this.view_inner().await) })
    }

    pub(super) fn refresh(&self) -> ApplicationFuture<ExternalClisView> {
        let this = self.clone();
        Box::pin(async move { Ok(this.refresh_inner().await) })
    }

    pub(super) fn start_claude_login(&self) -> ApplicationFuture<ExternalClisView> {
        let this = self.clone();
        Box::pin(async move { Ok(this.start_claude_login_inner().await) })
    }

    pub(super) fn cancel_claude_login(&self) -> ApplicationFuture<ExternalClisView> {
        let this = self.clone();
        Box::pin(async move { Ok(this.cancel_claude_login_inner().await) })
    }

    pub(super) async fn close(&self) {
        let flow = self.login.lock().await.take();
        if let Some(flow) = flow {
            flow.kill().await;
        }
    }

    async fn view_inner(&self) -> ExternalClisView {
        let login = self.inspect_login().await;
        let (claude, agy) = tokio::join!(probe_external_cli(CLAUDE_ID), probe_external_cli(AGY_ID));
        assemble_view(claude, agy, login)
    }

    async fn refresh_inner(&self) -> ExternalClisView {
        refresh_cli_search_path().await;
        self.view_inner().await
    }

    async fn start_claude_login_inner(&self) -> ExternalClisView {
        let mut stale = None;
        let mut failed = false;
        {
            let mut guard = self.login.lock().await;
            let pending = guard.as_mut().is_some_and(|flow| {
                matches!(flow.child.try_wait(), Ok(None))
                    && flow.started_at.elapsed() < LOGIN_TIMEOUT
            });
            if !pending {
                stale = guard.take();
                match spawn_claude_login().await {
                    Some(flow) => *guard = Some(flow),
                    None => failed = true,
                }
            }
        }
        if let Some(flow) = stale {
            flow.kill().await;
        }
        let (claude, agy) = tokio::join!(probe_external_cli(CLAUDE_ID), probe_external_cli(AGY_ID));
        let login = if failed {
            Some(ExternalCliLoginView {
                status: ExternalCliLoginStatus::Failed,
                auth_url: None,
            })
        } else {
            self.inspect_login().await
        };
        assemble_view(claude, agy, login)
    }

    async fn cancel_claude_login_inner(&self) -> ExternalClisView {
        self.close().await;
        let (claude, agy) = tokio::join!(probe_external_cli(CLAUDE_ID), probe_external_cli(AGY_ID));
        assemble_view(claude, agy, None)
    }

    async fn inspect_login(&self) -> Option<ExternalCliLoginView> {
        let mut stale = None;
        let result = {
            let mut guard = self.login.lock().await;
            let flow = guard.as_mut()?;
            match flow.child.try_wait() {
                Ok(Some(status)) => {
                    guard.take();
                    if status.success() {
                        None
                    } else {
                        Some(ExternalCliLoginView {
                            status: ExternalCliLoginStatus::Failed,
                            auth_url: None,
                        })
                    }
                }
                Ok(None) if flow.started_at.elapsed() < LOGIN_TIMEOUT => {
                    Some(ExternalCliLoginView {
                        status: ExternalCliLoginStatus::Pending,
                        auth_url: flow.auth_url(),
                    })
                }
                Ok(None) | Err(_) => {
                    stale = guard.take();
                    Some(ExternalCliLoginView {
                        status: ExternalCliLoginStatus::Failed,
                        auth_url: None,
                    })
                }
            }
        };
        if let Some(flow) = stale {
            flow.kill().await;
        }
        result
    }
}

async fn spawn_claude_login() -> Option<LoginFlow> {
    let program = cli_program(CLAUDE_ID).await?;
    let mut command = program.command();
    command
        .args(["auth", "login"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = command.spawn().ok()?;
    let stdout = child.stdout.take()?;
    let auth_url = Arc::new(parking_lot::Mutex::new(None));
    let url_slot = Arc::clone(&auth_url);
    let reader = tokio::spawn(async move {
        read_login_stdout(stdout, &url_slot).await;
    });
    Some(LoginFlow {
        child,
        auth_url,
        reader,
        started_at: Instant::now(),
    })
}

async fn read_login_stdout(stdout: ChildStdout, auth_url: &parking_lot::Mutex<Option<String>>) {
    let mut reader = BufReader::new(stdout);
    let mut buf = Vec::new();
    let mut found = false;
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(_) if !found => {
                let line = String::from_utf8_lossy(&buf);
                if let Some(url) = extract_auth_url(&line) {
                    *auth_url.lock() = Some(url);
                    found = true;
                }
            }
            Ok(_) => {}
        }
    }
}

fn extract_auth_url(line: &str) -> Option<String> {
    let start = line.find("https://")?;
    let tail = line.get(start..)?;
    let end = tail
        .find(|ch: char| ch.is_whitespace() || ch == '\x1b' || ch == '\x07')
        .unwrap_or(tail.len());
    let url = tail.get(..end)?;
    (url.len() > "https://".len()).then(|| url.to_owned())
}

fn gateway_status(status: ExternalCliProbeStatus) -> ExternalCliStatus {
    match status {
        ExternalCliProbeStatus::Ready => ExternalCliStatus::Ready,
        ExternalCliProbeStatus::SignedOut => ExternalCliStatus::SignedOut,
        ExternalCliProbeStatus::UpdateRequired => ExternalCliStatus::UpdateRequired,
        ExternalCliProbeStatus::NotInstalled => ExternalCliStatus::NotInstalled,
        ExternalCliProbeStatus::Unknown => ExternalCliStatus::Unknown,
    }
}

fn assemble_view(
    claude: ExternalCliProbe,
    agy: ExternalCliProbe,
    login: Option<ExternalCliLoginView>,
) -> ExternalClisView {
    if agy.status == ExternalCliProbeStatus::Ready && !AGY_REFRESHING.swap(true, Ordering::Relaxed)
    {
        tokio::spawn(async {
            refresh_agy_models().await;
            AGY_REFRESHING.store(false, Ordering::Relaxed);
        });
    }
    ExternalClisView {
        clis: vec![
            ExternalCliView {
                id: CLAUDE_ID,
                label: external_cli_label(CLAUDE_ID).unwrap_or(CLAUDE_ID),
                status: gateway_status(claude.status),
                version: claude.version,
                min_version: external_cli_min_version(CLAUDE_ID).unwrap_or(""),
                can_sign_in: true,
                login,
            },
            ExternalCliView {
                id: AGY_ID,
                label: external_cli_label(AGY_ID).unwrap_or(AGY_ID),
                status: gateway_status(agy.status),
                version: agy.version,
                min_version: external_cli_min_version(AGY_ID).unwrap_or(""),
                can_sign_in: false,
                login: None,
            },
        ],
    }
}
