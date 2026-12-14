//! Contained long-running commands: stdin, one bounded stdout/stderr ring with
//! a monotonic byte offset, and the exit code.
use crate::process_control::{self, GroupSignal};
use std::{
    collections::VecDeque,
    io,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::ChildStdin,
    sync::watch,
};
use tokio_util::sync::CancellationToken;

#[cfg(feature = "test-support")]
mod fixtures;
mod ledger;
#[cfg(target_os = "linux")]
mod linux;

pub use ledger::{reap_all, record, remove};

/// Combined log tail capacity, in bytes.
pub const LOG_CAPACITY: usize = 64 * 1024;
/// SIGKILL completion budget, not a graceful-shutdown allowance. The supervisor
/// retains the child and exit handles after expiry so cleanup can still finish.
pub const STOP_WAIT_LIMIT: Duration = Duration::from_secs(3);
/// Whether the pidfd fallback fixture is exercised on this host.
#[cfg(feature = "test-support")]
pub fn has_group_exit_notifications() -> bool {
    cfg!(target_os = "linux")
}

/// How the supervisor finished: the exit code (`None` for a signal), or why
/// completion failed.
pub type Exit = Result<Option<i32>, String>;

#[derive(Default)]
struct Log {
    ring: VecDeque<u8>,
    total: u64,
}

/// Owns a command tree. Dropping the handle requests tree termination.
pub struct BackgroundProcess {
    pid: u32,
    log: Arc<Mutex<Log>>,
    stdin: tokio::sync::Mutex<Option<ChildStdin>>,
    cancel: CancellationToken,
    running: watch::Receiver<Option<Exit>>,
}
impl BackgroundProcess {
    /// Start a command that is already prepared and sandboxed, with piped
    /// stdin, stdout and stderr and its own process group.
    pub fn start(mut command: tokio::process::Command) -> io::Result<Self> {
        let mut child = command.kill_on_drop(true).spawn()?;
        let pid = child
            .id()
            .ok_or_else(|| io::Error::other("Missing process id"))?;
        let tree = Tree(pid);
        if let Err(error) = process_control::contain(&child) {
            let _ = child.start_kill();
            return Err(error);
        }
        let log = Arc::new(Mutex::new(Log::default()));
        let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
            return Err(io::Error::other("Missing piped output"));
        };
        let stdin = child.stdin.take();
        let out = tokio::spawn(drain(stdout, log.clone()));
        let err = tokio::spawn(drain(stderr, log.clone()));
        let cancel = CancellationToken::new();
        let stopped = cancel.clone();
        let (send, running) = watch::channel(None);
        tokio::spawn(async move {
            tokio::select! {
                _ = child.wait() => {},
                () = stopped.cancelled() => {},
            }
            stopped.cancel();
            drop(tree); // Includes descendants after a launcher exits.
            let completion = finish(&mut child, pid);
            tokio::pin!(completion);
            let result = tokio::time::timeout(STOP_WAIT_LIMIT, &mut completion).await;
            match result {
                Ok(result) => {
                    let _ = send.send(Some(result.map_err(|error| error.to_string())));
                }
                Err(_) => {
                    let _ = send.send(Some(Err("Kill completion timed out".into())));
                    // Dropping a registry entry must not abandon an unreaped child
                    // or the pinned descendants whose exit is still outstanding.
                    let _ = completion.await;
                }
            }
            out.abort();
            err.abort();
        });
        Ok(Self {
            pid,
            log,
            stdin: tokio::sync::Mutex::new(stdin),
            cancel,
            running,
        })
    }
    /// Process id of the containment leader.
    pub fn pid(&self) -> u32 {
        self.pid
    }
    /// Whether the containment supervisor has finished.
    pub fn is_running(&self) -> bool {
        self.running.borrow().is_none()
    }
    /// How the command finished; `None` while it runs.
    pub fn exit(&self) -> Option<Exit> {
        self.running.borrow().clone()
    }
    /// Signal shared by proxy connections and the tree owner.
    pub fn cancellation(&self) -> CancellationToken {
        self.cancel.clone()
    }
    /// The output after byte offset `cursor`, the offset after it, and whether
    /// text before it was dropped from the ring. Invalid partial UTF-8 at a
    /// boundary is replaced.
    pub fn log_since(&self, cursor: u64) -> (String, u64, bool) {
        let Ok(log) = self.log.lock() else {
            return (String::new(), cursor, false);
        };
        let oldest = log.total - log.ring.len() as u64;
        let from = cursor.clamp(oldest, log.total);
        let skip = usize::try_from(from - oldest).unwrap_or(usize::MAX);
        let bytes: Vec<u8> = log.ring.iter().skip(skip).copied().collect();
        (
            String::from_utf8_lossy(&bytes).into_owned(),
            log.total,
            cursor < oldest,
        )
    }
    /// Write `text` to the command's stdin.
    pub async fn write_stdin(&self, text: &str) -> io::Result<()> {
        let mut stdin = self.stdin.lock().await;
        let pipe = stdin
            .as_mut()
            .ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))?;
        pipe.write_all(text.as_bytes()).await?;
        pipe.flush().await
    }
    /// Resolve once the command has finished, by itself or by a stop.
    pub async fn wait(&self) -> Exit {
        let mut running = self.running.clone();
        match running.wait_for(Option::is_some).await {
            Ok(exit) => exit.clone().unwrap_or(Ok(None)),
            Err(error) => Err(error.to_string()),
        }
    }
    /// TERM the group, wait the termination grace, then KILL; resolve after
    /// tree termination and child reaping.
    pub async fn stop(&self) -> io::Result<Option<i32>> {
        if self.is_running() {
            let _ = process_control::signal_group(self.pid, GroupSignal::Terminate);
            let grace = process_control::TERMINATION_GRACE;
            let _ = tokio::time::timeout(grace, self.wait()).await;
        }
        self.cancel.cancel();
        self.wait().await.map_err(io::Error::other)
    }
}
async fn finish(child: &mut tokio::process::Child, pid: u32) -> io::Result<Option<i32>> {
    #[cfg(target_os = "linux")]
    let result = linux::wait_for_group(pid).await;
    #[cfg(not(target_os = "linux"))]
    let result = {
        let _ = pid;
        Ok::<(), io::Error>(())
    };
    let reaped = child.wait().await;
    #[cfg(feature = "test-support")]
    fixtures::completion().await?;
    result.and(reaped.map(|status| status.code()))
}
impl Drop for BackgroundProcess {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}
struct Tree(u32);
impl Drop for Tree {
    fn drop(&mut self) {
        let _ = process_control::signal_group(self.0, GroupSignal::Kill);
    }
}
async fn drain(mut stream: impl AsyncRead + Unpin, log: Arc<Mutex<Log>>) {
    let mut bytes = [0; 4096];
    while let Ok(n) = stream.read(&mut bytes).await {
        if n == 0 {
            break;
        }
        if let Ok(mut log) = log.lock() {
            let excess = (log.ring.len() + n).saturating_sub(LOG_CAPACITY);
            log.ring.drain(..excess);
            log.ring.extend(bytes.iter().take(n));
            log.total += n as u64;
        }
    }
}
