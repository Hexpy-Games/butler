//! Status probing and sign-in flow for external subscription CLIs.

use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, ChildStdout, Command};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

use butler_gateway::gateway::{
    ApplicationFuture, ExternalCliLoginStatus, ExternalCliLoginView, ExternalCliStatus,
    ExternalCliView, ExternalClisView,
};

const CLAUDE_ID: &str = "claude-subscription";
const CLAUDE_LABEL: &str = "Claude";
const CLAUDE_MIN_VERSION: &str = "2.1.296";

const AGY_ID: &str = "agy";
const AGY_LABEL: &str = "Gemini (Antigravity)";
const AGY_MIN_VERSION: &str = "1.5.26";

const PROBE_TIMEOUT: Duration = Duration::from_secs(15);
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
        let (claude, agy) = tokio::join!(probe_claude(), probe_agy());
        assemble_view(claude, agy, login)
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
                match spawn_claude_login() {
                    Some(flow) => *guard = Some(flow),
                    None => failed = true,
                }
            }
        }
        if let Some(flow) = stale {
            flow.kill().await;
        }
        let (claude, agy) = tokio::join!(probe_claude(), probe_agy());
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
        let (claude, agy) = tokio::join!(probe_claude(), probe_agy());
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

fn spawn_claude_login() -> Option<LoginFlow> {
    let program = butler_turn::btcc::cli_binary(CLAUDE_ID)?;
    let mut command = Command::new(program);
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

struct ProbeResult {
    status: ExternalCliStatus,
    version: Option<String>,
}

fn assemble_view(
    claude: ProbeResult,
    agy: ProbeResult,
    login: Option<ExternalCliLoginView>,
) -> ExternalClisView {
    ExternalClisView {
        clis: vec![
            ExternalCliView {
                id: CLAUDE_ID,
                label: CLAUDE_LABEL,
                status: claude.status,
                version: claude.version,
                min_version: CLAUDE_MIN_VERSION,
                can_sign_in: true,
                login,
            },
            ExternalCliView {
                id: AGY_ID,
                label: AGY_LABEL,
                status: agy.status,
                version: agy.version,
                min_version: AGY_MIN_VERSION,
                can_sign_in: false,
                login: None,
            },
        ],
    }
}

enum CommandRun {
    SpawnFailed,
    TimedOut,
    Exited { success: bool, stdout: Vec<u8> },
}

async fn run_probe_command(program: &str, args: &[&str]) -> CommandRun {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let Ok(child) = command.spawn() else {
        return CommandRun::SpawnFailed;
    };
    match tokio::time::timeout(PROBE_TIMEOUT, child.wait_with_output()).await {
        Ok(Ok(output)) => CommandRun::Exited {
            success: output.status.success(),
            stdout: output.stdout,
        },
        Ok(Err(_)) => CommandRun::SpawnFailed,
        Err(_) => CommandRun::TimedOut,
    }
}

async fn probe_version(program: &str, min_version: &str) -> Result<String, ProbeResult> {
    match run_probe_command(program, &["--version"]).await {
        CommandRun::SpawnFailed | CommandRun::Exited { success: false, .. } => Err(ProbeResult {
            status: ExternalCliStatus::NotInstalled,
            version: None,
        }),
        CommandRun::TimedOut => Err(ProbeResult {
            status: ExternalCliStatus::Unknown,
            version: None,
        }),
        CommandRun::Exited {
            success: true,
            stdout,
        } => {
            let text = String::from_utf8_lossy(&stdout);
            let Some(version) = text.split_whitespace().next().map(str::to_owned) else {
                return Err(ProbeResult {
                    status: ExternalCliStatus::Unknown,
                    version: None,
                });
            };
            let below = matches!(
                (version_parts(&version), version_parts(min_version)),
                (Some(a), Some(b)) if a < b
            );
            if below {
                return Err(ProbeResult {
                    status: ExternalCliStatus::UpdateRequired,
                    version: Some(version),
                });
            }
            Ok(version)
        }
    }
}

async fn probe_claude() -> ProbeResult {
    let Some(program) = butler_turn::btcc::cli_binary(CLAUDE_ID) else {
        return ProbeResult {
            status: ExternalCliStatus::NotInstalled,
            version: None,
        };
    };
    let version = match probe_version(&program, CLAUDE_MIN_VERSION).await {
        Ok(version) => version,
        Err(result) => return result,
    };
    let status = match run_probe_command(&program, &["auth", "status", "--json"]).await {
        CommandRun::TimedOut | CommandRun::SpawnFailed => ExternalCliStatus::Unknown,
        CommandRun::Exited { stdout, .. } => {
            let logged_in = serde_json::from_slice::<Value>(&stdout)
                .ok()
                .and_then(|value| value.get("loggedIn").and_then(Value::as_bool))
                .unwrap_or(false);
            if logged_in {
                ExternalCliStatus::Ready
            } else {
                ExternalCliStatus::SignedOut
            }
        }
    };
    ProbeResult {
        status,
        version: Some(version),
    }
}

async fn probe_agy() -> ProbeResult {
    let Some(program) = butler_turn::btcc::cli_binary(AGY_ID) else {
        return ProbeResult {
            status: ExternalCliStatus::NotInstalled,
            version: None,
        };
    };
    let version = match probe_version(&program, AGY_MIN_VERSION).await {
        Ok(version) => version,
        Err(result) => return result,
    };
    let status = match run_probe_command(&program, &["models"]).await {
        CommandRun::TimedOut | CommandRun::SpawnFailed => ExternalCliStatus::Unknown,
        CommandRun::Exited { success: true, .. } => ExternalCliStatus::Ready,
        CommandRun::Exited { success: false, .. } => ExternalCliStatus::SignedOut,
    };
    ProbeResult {
        status,
        version: Some(version),
    }
}

fn version_parts(v: &str) -> Option<Vec<u64>> {
    v.split('.').map(|p| p.parse().ok()).collect()
}
