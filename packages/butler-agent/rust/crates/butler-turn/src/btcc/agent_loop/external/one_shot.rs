//! One tool-free question to an external program: it starts, reads one input, answers and leaves nothing behind.

mod claude;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{
    Arc,
    atomic::{AtomicI64, Ordering},
};
use std::time::Duration;

use butler_platform::process_control::{self, GroupSignal, TERMINATION_GRACE, signal_group};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdout};
use tokio::sync::Semaphore;
use tokio::time::timeout;
use tokio_util::{sync::CancellationToken, task::TaskTracker};
use tracing::Instrument;

use super::cli_path::{CliProgram, cli_program};
use super::cli_status::{CommandRun, meets_min_version, run_probe_command};
use crate::btcc::ReasoningEffort;

const RUNS_PER_PROGRAM: usize = 2;
/// Rest after a sign-out, or a usage limit whose reset time is unknown.
const DEFAULT_REST_SECONDS: i64 = 15 * 60;
/// The longest rest a reported reset time can ask for; a later time is not a plan's reset.
const MAX_REST_SECONDS: i64 = 8 * 24 * 60 * 60;
/// How long a program that has answered gets to exit by itself.
const EXIT_GRACE: Duration = Duration::from_secs(5);

/// One question: Butler's instructions and the data to apply them to.
pub struct OneShotRequest {
    pub model: String,
    pub effort: ReasoningEffort,
    pub instructions: String,
    pub input: String,
}

/// What a program answered.
pub struct OneShotAnswer {
    pub text: String,
    /// Token counts, with the Anthropic Messages API's field names.
    pub usage: Value,
}

/// Why a question got no answer.
#[derive(Debug, thiserror::Error)]
pub enum OneShotError {
    #[error("external_agent_cancelled")]
    Cancelled,
    /// A limit or sign-out was hit and its rest is not over.
    #[error("external_agent_resting")]
    Resting,
    #[error("external_agent_not_found")]
    NotFound,
    /// The program is too old, or it reported tools although none were allowed.
    #[error("external_agent_not_isolated")]
    NotIsolated,
    #[error("external_agent_sign_in_required")]
    SignedOut,
    #[error("external_agent_limit_reached")]
    LimitReached {
        /// Epoch seconds.
        reset: Option<i64>,
    },
    #[error("external_agent_failed")]
    Failed,
    #[error("external_agent_io_failed: {0}")]
    Io(#[from] std::io::Error),
}

/// Everything that differs between programs.
struct Definition {
    provider: &'static str,
    environment: &'static [(&'static str, &'static str)],
    /// An older program may ignore part of `environment`.
    min_version: &'static str,
    args: fn(&OneShotRequest) -> Vec<String>,
    input: fn(&OneShotRequest) -> String,
    /// Reads one output message; returns the outcome once the program reported it.
    read: fn(&mut Observed, &Value) -> Option<Result<OneShotAnswer, OneShotError>>,
}

/// What a run reported before its result.
#[derive(Default)]
struct Observed {
    isolated: bool,
    signed_out: bool,
    limited: bool,
    reset: Option<i64>,
}

struct Program {
    definition: &'static Definition,
    permits: Semaphore,
    /// Working folders not in use, by number. The names repeat because a program may keep a record per folder it ran in.
    folders: parking_lot::Mutex<Vec<usize>>,
    /// Epoch seconds before which the program is not started.
    rest_until: AtomicI64,
}

/// Runs external programs once per question.
pub struct OneShotRunner {
    root: PathBuf,
    programs: Vec<Arc<Program>>,
    runs: TaskTracker,
    stop: CancellationToken,
}

impl OneShotRunner {
    /// A runner whose programs work in folders under `data_root`.
    pub fn new(data_root: &Path) -> Self {
        let programs = [&claude::DEFINITION]
            .into_iter()
            .map(|definition| {
                Arc::new(Program {
                    definition,
                    permits: Semaphore::new(RUNS_PER_PROGRAM),
                    folders: parking_lot::Mutex::new((0..RUNS_PER_PROGRAM).collect()),
                    rest_until: AtomicI64::new(0),
                })
            })
            .collect();
        Self {
            root: data_root.join("external").join("one-shot"),
            programs,
            runs: TaskTracker::new(),
            stop: CancellationToken::new(),
        }
    }

    fn program(&self, provider: &str) -> Option<&Arc<Program>> {
        self.programs
            .iter()
            .find(|program| program.definition.provider == provider)
    }

    /// Whether a program answers for `provider`.
    pub fn answers(&self, provider: &str) -> bool {
        self.program(provider).is_some()
    }

    /// Ends the rest of `provider`'s program: it has just answered elsewhere, so it works again.
    pub fn end_rest(&self, provider: &str) {
        if let Some(program) = self.program(provider) {
            program.rest_until.store(0, Ordering::Release);
        }
    }

    /// Asks the program of `provider` once. The run is its own task, so a
    /// caller that stops waiting still has the program stopped and its folder
    /// removed.
    pub async fn run(
        &self,
        provider: &str,
        request: OneShotRequest,
        cancellation: &CancellationToken,
    ) -> Result<OneShotAnswer, OneShotError> {
        let program = self.program(provider).ok_or(OneShotError::NotFound)?;
        let stop = self.stop.child_token();
        let _stop_when_dropped = stop.clone().drop_guard();
        let run = program.clone().run(self.root.clone(), request, stop);
        let task = self.runs.spawn(run.instrument(tracing::Span::current()));
        tokio::select! {
            biased;
            () = cancellation.cancelled() => Err(OneShotError::Cancelled),
            joined = task => joined.unwrap_or(Err(OneShotError::Failed)),
        }
    }

    /// Stops running programs and waits until they and their folders are gone.
    pub async fn close(&self) {
        self.stop.cancel();
        self.runs.close();
        self.runs.wait().await;
    }
}

impl Program {
    async fn run(
        self: Arc<Self>,
        root: PathBuf,
        request: OneShotRequest,
        stop: CancellationToken,
    ) -> Result<OneShotAnswer, OneShotError> {
        let ready = async {
            let permit = self
                .permits
                .acquire()
                .await
                .map_err(|_| OneShotError::Cancelled)?;
            // Checked after the wait: a run ahead of this one may have reached the limit.
            if now() < self.rest_until.load(Ordering::Acquire) {
                return Err(OneShotError::Resting);
            }
            let program = cli_program(self.definition.provider)
                .await
                .ok_or(OneShotError::NotFound)?;
            Ok((permit, program))
        };
        let (_permit, program) = tokio::select! {
            biased;
            () = stop.cancelled() => return Err(OneShotError::Cancelled),
            ready = ready => ready?,
        };
        let number = self.folders.lock().pop().ok_or(OneShotError::Failed)?;
        let folder = root.join(format!("{}-{number}", self.definition.provider));
        let result = self.run_in(&folder, &program, &request, &stop).await;
        let _ = tokio::fs::remove_dir_all(&folder).await;
        self.folders.lock().push(number);
        self.rest_after(&result);
        result
    }

    fn rest_after(&self, result: &Result<OneShotAnswer, OneShotError>) {
        let now = now();
        let until = match result {
            Err(OneShotError::LimitReached { reset }) => reset
                .filter(|reset| *reset > now && *reset <= now + MAX_REST_SECONDS)
                .unwrap_or(now + DEFAULT_REST_SECONDS),
            Err(OneShotError::SignedOut) => now + DEFAULT_REST_SECONDS,
            _ => return,
        };
        self.rest_until.fetch_max(until, Ordering::AcqRel);
    }

    async fn run_in(
        &self,
        folder: &Path,
        program: &CliProgram,
        request: &OneShotRequest,
        stop: &CancellationToken,
    ) -> Result<OneShotAnswer, OneShotError> {
        match tokio::fs::remove_dir_all(folder).await {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        let created = folder.to_owned();
        tokio::task::spawn_blocking(move || {
            if let Some(parent) = created.parent() {
                butler_platform::secure_fs::create_private_dir_all(parent)?;
            }
            butler_platform::secure_fs::create_private_dir(&created)
        })
        .await
        .map_err(std::io::Error::other)??;
        // Judged before the program gets the input: it reports its version only after reading it.
        let new_enough = tokio::select! {
            biased;
            () = stop.cancelled() => return Err(OneShotError::Cancelled),
            new_enough = self.is_new_enough(program, folder) => new_enough,
        };
        if !new_enough {
            return Err(OneShotError::NotIsolated);
        }
        let mut command = program.command();
        command
            .args((self.definition.args)(request))
            .envs(self.definition.environment.iter().copied())
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        process_control::isolate_group(command.as_std_mut());
        let mut child = command.spawn().map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound => OneShotError::NotFound,
            _ => OneShotError::Io(error),
        })?;
        if let Err(error) = process_control::contain(&child) {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err(error.into());
        }
        let result = tokio::select! {
            biased;
            () = stop.cancelled() => Err(OneShotError::Cancelled),
            result = converse(&mut child, self.definition, request) => result,
        };
        end(&mut child, &result, stop).await;
        result
    }

    /// Whether `program`, started in `folder`, shows a version of at least `min_version`.
    async fn is_new_enough(&self, program: &CliProgram, folder: &Path) -> bool {
        matches!(run_probe_command(program, &["--version"], Some(folder)).await,
            CommandRun::Exited { success: true, stdout }
                if String::from_utf8_lossy(&stdout)
                    .split_whitespace()
                    .next()
                    .is_some_and(|version| meets_min_version(version, self.definition.min_version)))
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Writes the input while reading the output until the outcome is reported; a
/// program may answer without reading all of its input.
async fn converse(
    child: &mut Child,
    definition: &Definition,
    request: &OneShotRequest,
) -> Result<OneShotAnswer, OneShotError> {
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(OneShotError::Failed);
    };
    let input = (definition.input)(request);
    tokio::select! {
        biased;
        result = read_outcome(definition, stdout) => result,
        never = async move {
            // A write error is ignored: the output tells what happened.
            let _ = stdin.write_all(input.as_bytes()).await;
            drop(stdin);
            std::future::pending().await
        } => never,
    }
}

async fn read_outcome(
    definition: &Definition,
    stdout: ChildStdout,
) -> Result<OneShotAnswer, OneShotError> {
    let mut lines = BufReader::new(stdout).lines();
    let mut observed = Observed::default();
    while let Some(line) = lines.next_line().await? {
        let Ok(message) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        if let Some(outcome) = (definition.read)(&mut observed, &message) {
            return outcome;
        }
    }
    Err(OneShotError::Failed)
}

/// Lets a finished program exit by itself, then stops it and everything it started.
async fn end(
    child: &mut Child,
    result: &Result<OneShotAnswer, OneShotError>,
    stop: &CancellationToken,
) {
    let Some(pid) = child.id() else { return };
    let may_exit = !matches!(
        result,
        Err(OneShotError::Cancelled | OneShotError::NotIsolated)
    );
    let exited = may_exit
        && tokio::select! {
            biased;
            () = stop.cancelled() => false,
            waited = timeout(EXIT_GRACE, child.wait()) => waited.is_ok(),
        };
    if !exited {
        // A stop request first where the host has one: the program may be saving a renewed sign-in.
        let _ = signal_group(pid, GroupSignal::Terminate);
        let _ = timeout(TERMINATION_GRACE, child.wait()).await;
    }
    let _ = signal_group(pid, GroupSignal::Kill);
    let _ = child.wait().await;
}
