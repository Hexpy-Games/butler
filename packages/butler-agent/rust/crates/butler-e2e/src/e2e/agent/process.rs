//! Process control of the agent child and the exit statuses the harness
//! collected: every intentional stop must exit 0 and a crash must not, since
//! launchd (`KeepAlive: {SuccessfulExit: false}`) and systemd
//! (`Restart=on-failure`) restart only an Agent that exits non-zero.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use butler_platform::instance::{StopError, request_stop};

use super::Agent;
use crate::e2e::{HarnessError, harness_error};

impl Agent {
    /// The current process's complete log, without concatenating earlier starts.
    pub async fn current_logs(&self) -> Result<String, HarnessError> {
        let bytes =
            tokio::fs::read(self.launch.logs.join(format!("agent-{}.log", self.starts))).await?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Starts the agent process without waiting for its gateway (the process
    /// must not be running); returns its PID.
    pub fn start_process(&mut self) -> Result<u32, HarnessError> {
        if self.child.is_some() {
            return Err(harness_error("start_process while the agent is running"));
        }
        self.launch_child()?;
        self.pid()
            .ok_or_else(|| harness_error("the started agent has no PID"))
    }

    /// SIGKILL: no drain, no shutdown hooks.
    pub fn kill9(&mut self) -> Result<(), HarnessError> {
        if let Some(mut child) = self.child.take() {
            child.kill()?;
            let status = child.wait()?;
            self.exits.push((child.id(), status));
        }
        Ok(())
    }

    /// A stop request (SIGTERM) and wait for exit (bounded). It is a
    /// requested stop, so the process must exit 0: launchd (`SuccessfulExit:
    /// false`) and systemd (`Restart=on-failure`) restart an Agent that exits
    /// otherwise. A host without stop signals (Windows) stops the agent
    /// through `butler stop`, which announces the stop and delivers it to the
    /// instance's control endpoint.
    pub async fn terminate(&mut self) -> Result<(), HarnessError> {
        let Some(mut child) = self.child.take() else {
            return Ok(());
        };
        let started = Instant::now();
        let unix_us = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_micros());
        eprintln!("harness stop: pid={} unix_us={unix_us}", child.id());
        if let Err(StopError::Unsupported) = request_stop(child.id()) {
            let stop = self.cli(&["stop", "--json"])?;
            if stop.code != Some(0) {
                child.kill()?;
                child.wait()?;
                return Err(harness_error(format!(
                    "butler stop failed: {} {}",
                    stop.stdout, stop.stderr
                )));
            }
        }
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut polls = 0;
        let mut previous_poll = started;
        let mut max_poll_gap = Duration::ZERO;
        loop {
            let now = Instant::now();
            max_poll_gap = max_poll_gap.max(now.duration_since(previous_poll));
            previous_poll = now;
            polls += 1;
            if let Some(status) = child.try_wait()? {
                eprintln!(
                    "harness exit: pid={} elapsed={:?} polls={polls} max_poll_gap={max_poll_gap:?} status={status}",
                    child.id(),
                    started.elapsed()
                );
                self.exits.push((child.id(), status));
                if status.code() != Some(0) {
                    return Err(harness_error(format!(
                        "agent exited with {status} after SIGTERM; a requested stop must exit 0"
                    )));
                }
                return Ok(());
            }
            if Instant::now() > deadline {
                child.kill()?;
                child.wait()?;
                return Err(harness_error("agent did not exit within 30s of SIGTERM"));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// Collects an exited process so the agent can be started again; returns
    /// its exit status when there was one to collect.
    pub fn reap(&mut self) -> Option<ExitStatus> {
        let mut child = self.child.take()?;
        let status = child.wait().ok()?;
        self.exits.push((child.id(), status));
        Some(status)
    }

    /// The exit status of the child `pid`, once the harness has reaped it.
    pub fn exit_status(&self, pid: u32) -> Option<ExitStatus> {
        self.exits
            .iter()
            .rev()
            .find(|(exited, _)| *exited == pid)
            .map(|(_, status)| *status)
    }
}

/// Points the command's output at fresh files in `dir`, not pipes: a
/// replacement service the command starts may keep a pipe's write end open
/// (Windows children inherit every inheritable handle), which would hold a
/// pipe reader until that service exits. Returns the stdout and stderr paths.
pub(super) fn capture_to_files(
    command: &mut Command,
    dir: &Path,
) -> Result<(PathBuf, PathBuf), HarnessError> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    std::fs::create_dir_all(dir)?;
    let stdout = dir.join(format!("cli-{id}.stdout"));
    let stderr = dir.join(format!("cli-{id}.stderr"));
    command
        .stdin(Stdio::null())
        .stdout(File::create(&stdout)?)
        .stderr(File::create(&stderr)?);
    Ok((stdout, stderr))
}

/// The real listener's port, published by this child (never a stale instance).
pub(super) fn bound_port(data: &Path, pid: Option<u32>) -> Option<u16> {
    let record = crate::e2e::stop_intent::instance_record(data)?;
    if record["pid"] != pid? {
        return None;
    }
    let endpoint = record["app_endpoint"].as_str()?;
    reqwest::Url::parse(endpoint).ok()?.port()
}

/// Bounded stdout/stderr diagnostic, including an alive but unready agent.
pub(super) fn log_tail(path: &Path) -> String {
    let read = || -> std::io::Result<String> {
        let mut file = File::open(path)?;
        let length = file.metadata()?.len();
        file.seek(SeekFrom::Start(length.saturating_sub(16 * 1024)))?;
        let mut bytes = Vec::new();
        file.take(16 * 1024).read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    read().unwrap_or_else(|error| format!("agent log unavailable: {error}"))
}

/// Command file errors and the last 16 KiB of every agent start's log, on stderr.
pub(super) fn print_failure_logs(dir: &Path, starts: u32) {
    use std::io::Write;
    let mut stderr = std::io::stderr().lock();
    for start in 1..=starts {
        let path = dir.join(format!("agent-{start}.log"));
        // Diagnostics must never cause a second panic during unwinding.
        if let Ok(bytes) = std::fs::read(&path) {
            let log = String::from_utf8_lossy(&bytes);
            let mut errors = log
                .lines()
                .filter(|line| line.contains("command_file_error"))
                .peekable();
            if errors.peek().is_some() {
                let _ = writeln!(
                    stderr,
                    "\n--- {} (command_file_error lines) ---",
                    path.display()
                );
                for line in errors.by_ref().take(100) {
                    let _ = writeln!(stderr, "{line}");
                }
                let remaining = errors.count();
                if remaining > 0 {
                    let _ = writeln!(stderr, "... {remaining} more");
                }
            }
        }
        let _ = writeln!(
            stderr,
            "\n--- {} (last 16 KiB) ---\n{}",
            path.display(),
            log_tail(&path)
        );
    }
}

/// Whether the agent outlived the failed scenario, or how it ended.
pub(super) fn print_liveness(child: Option<&mut Child>, exits: &[(u32, ExitStatus)]) {
    use std::io::Write;
    let state = match child {
        Some(child) => match child.try_wait() {
            Ok(None) => format!("agent pid {} still running at teardown", child.id()),
            Ok(Some(status)) => {
                format!("agent pid {} exited before teardown: {status}", child.id())
            }
            Err(error) => format!("agent pid {} state unknown: {error}", child.id()),
        },
        None => match exits.last() {
            Some((pid, status)) => {
                format!("no agent running at teardown; last exit pid {pid}: {status}")
            }
            None => "no agent running at teardown".to_owned(),
        },
    };
    // Diagnostics must never cause a second panic during unwinding.
    let _ = writeln!(std::io::stderr().lock(), "\n--- {state} ---");
}

/// Every regular file under `dir`, concatenated (lossy UTF-8).
pub fn read_all(dir: &Path) -> String {
    let mut out = String::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.push_str(&read_all(&path));
        } else if let Ok(bytes) = fs::read(&path) {
            out.push_str(&String::from_utf8_lossy(&bytes));
            out.push('\n');
        }
    }
    out
}

impl Agent {
    pub(super) fn dispatch_held(&self) -> bool {
        self.launch
            .env
            .iter()
            .any(|(key, value)| key == "BUTLER_E2E_HOLD_DISPATCH_READY" && value == "1")
    }
    /// A rejected cached token is a change signal, rather than a reason to
    /// reread the credential file on every readiness poll.
    pub(super) async fn refresh_rejected_token(&mut self, gateway: &super::Gateway) -> bool {
        if let Ok(reply) = gateway.get("/health").await
            && reply.status == 401
            && let Some(token) = self.launch.data_folder_token()
            && token != self.launch.token
        {
            self.launch.token = token;
            return true;
        }
        false
    }
}
