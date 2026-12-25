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
    sync::{Notify, watch},
};
use tokio_util::sync::CancellationToken;

mod ledger;
mod lines;
#[cfg(target_os = "linux")]
mod linux;

pub use ledger::{reap_all, record, remove};
pub use lines::{LINE_BYTES, LINE_LIMIT, Line, Lines};

/// Combined log tail capacity, in bytes.
pub const LOG_CAPACITY: usize = 64 * 1024;
/// SIGKILL completion budget, not a graceful-shutdown allowance. The supervisor
/// retains the child and exit handles after expiry so cleanup can still finish.
pub const STOP_WAIT_LIMIT: Duration = Duration::from_secs(3);
/// How long the exit waits for the output pipes to be read to their end.
const DRAIN_LIMIT: Duration = Duration::from_secs(1);

/// How the supervisor finished: the exit code (`None` for a signal), or why
/// completion failed.
pub type Exit = Result<Option<i32>, String>;

#[derive(Default)]
struct Log {
    ring: VecDeque<u8>,
    total: u64,
    splitter: lines::Splitter,
}

/// Owns a command tree. Dropping the handle requests tree termination.
pub struct BackgroundProcess {
    pid: u32,
    log: Arc<Mutex<Log>>,
    stdin: tokio::sync::Mutex<Option<ChildStdin>>,
    cancel: CancellationToken,
    running: watch::Receiver<Option<Exit>>,
    line: Arc<Notify>,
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
        let line = Arc::new(Notify::new());
        let mut out = tokio::spawn(drain(stdout, log.clone(), Some(line.clone())));
        let mut err = tokio::spawn(drain(stderr, log.clone(), None));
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
                    // The tree is gone, so the pipes end; a descendant that left the group cannot hold the exit back.
                    let _ = tokio::time::timeout(DRAIN_LIMIT, async {
                        let _ = tokio::join!(&mut out, &mut err);
                    })
                    .await;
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
            line,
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
    /// The stdout lines nobody took yet.
    pub fn lines(&self) -> Lines {
        self.log
            .lock()
            .map(|log| log.splitter.lines.clone())
            .unwrap_or_default()
    }
    /// Forgets the lines a log read from `cursor` up to `next` returned, and
    /// says where that output began: the log may have dropped what came before.
    pub fn forget_lines(&self, cursor: u64, next: u64) -> u64 {
        let Ok(mut log) = self.log.lock() else {
            return cursor;
        };
        let from = cursor.max(log.total - log.ring.len() as u64);
        log.splitter.lines.forget(cursor, from, next);
        from
    }
    /// Forgets the lines before `end`, whatever the log still holds.
    pub fn take_lines(&self, end: u64) {
        if let Ok(mut log) = self.log.lock() {
            log.splitter.lines.forget(0, 0, end);
        }
    }
    /// Resolves when a stdout line waits to be taken.
    pub async fn next_line(&self) {
        loop {
            let notified = self.line.notified();
            if !self.lines().is_empty() {
                return;
            }
            notified.await;
        }
    }
    /// The last output line that is not blank, at most 500 characters.
    pub fn last_line(&self) -> String {
        let (text, ..) = self.log_since(0);
        text.lines()
            .rev()
            .map(str::trim_end)
            .find(|line| !line.is_empty())
            .map(|line| line.chars().take(500).collect())
            .unwrap_or_default()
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
async fn drain(
    mut stream: impl AsyncRead + Unpin,
    log: Arc<Mutex<Log>>,
    line: Option<Arc<Notify>>,
) {
    let mut bytes = [0; 4096];
    while let Ok(n) = stream.read(&mut bytes).await {
        if n == 0 {
            break;
        }
        let mut ended = false;
        if let Ok(mut log) = log.lock() {
            if line.is_some() {
                let offset = log.total;
                let chunk = bytes.get(..n).unwrap_or_default();
                ended = log.splitter.feed(chunk, offset);
            }
            let excess = (log.ring.len() + n).saturating_sub(LOG_CAPACITY);
            log.ring.drain(..excess);
            log.ring.extend(bytes.iter().take(n));
            log.total += n as u64;
        }
        if ended && let Some(line) = &line {
            line.notify_one();
        }
    }
}
