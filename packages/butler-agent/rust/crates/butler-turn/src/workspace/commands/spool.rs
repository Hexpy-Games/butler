use std::path::{Path, PathBuf};

use tokio::fs::{File, OpenOptions};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::process::{ChildStderr, ChildStdout};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use super::process::{CaptureSink, ProcessHost};
use super::{CommandError, GuidedSummary, SpooledPayload};
use crate::workspace::CommandCode;

pub(super) struct Spool {
    stdout_path: PathBuf,
    stderr_path: PathBuf,
    payload_path: PathBuf,
    stdout_file: File,
    stderr_file: File,
}

pub(super) struct Capture {
    stdout: JoinHandle<std::io::Result<()>>,
    stderr: JoinHandle<std::io::Result<()>>,
    failure: mpsc::Receiver<CommandError>,
    stop: CancellationToken,
}

impl Spool {
    pub(super) async fn create(butler_data: &Path) -> Result<Self, CommandError> {
        let root = butler_data.join("runtime/btcc/command-spool");
        tokio::fs::create_dir_all(&root)
            .await
            .map_err(CommandError::io)?;
        let id = format!("{}-{}", std::process::id(), uuid::Uuid::new_v4());
        let stdout_path = root.join(format!("{id}.stdout"));
        let stderr_path = root.join(format!("{id}.stderr"));
        let payload_path = root.join(format!("{id}.payload"));
        let stdout_file = exclusive(&stdout_path).await?;
        let stderr_file = match exclusive(&stderr_path).await {
            Ok(file) => file,
            Err(error) => {
                let _ = tokio::fs::remove_file(&stdout_path).await;
                return Err(error);
            }
        };
        Ok(Self {
            stdout_path,
            stderr_path,
            payload_path,
            stdout_file,
            stderr_file,
        })
    }

    pub(super) fn capture(
        self,
        host: &dyn ProcessHost,
        stdout: ChildStdout,
        stderr: ChildStderr,
    ) -> (SpoolPaths, Capture) {
        let paths = SpoolPaths {
            stdout: self.stdout_path,
            stderr: self.stderr_path,
            payload: self.payload_path,
        };
        let (failure_tx, failure) = mpsc::channel(2);
        let stop = CancellationToken::new();
        let stdout_task = tokio::spawn(report_copy(
            stdout,
            host.capture_sink(self.stdout_file),
            failure_tx.clone(),
            stop.clone(),
        ));
        let stderr_task = tokio::spawn(report_copy(
            stderr,
            host.capture_sink(self.stderr_file),
            failure_tx,
            stop.clone(),
        ));
        (
            paths,
            Capture {
                stdout: stdout_task,
                stderr: stderr_task,
                failure,
                stop,
            },
        )
    }

    pub(super) async fn discard(self) {
        drop(self.stdout_file);
        drop(self.stderr_file);
        for path in [&self.stdout_path, &self.stderr_path, &self.payload_path] {
            let _ = tokio::fs::remove_file(path).await;
        }
    }
}

/// How output capture ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CaptureEnd {
    /// The streams reached end of file.
    Drained,
    /// Capture was stopped; cancelled reader tasks are not failures.
    Stopped,
}

pub(super) struct SpoolPaths {
    stdout: PathBuf,
    stderr: PathBuf,
    payload: PathBuf,
}

impl Capture {
    pub(super) async fn failure(&mut self) -> CommandError {
        match self.failure.recv().await {
            Some(error) => error,
            None => std::future::pending().await,
        }
    }
    pub(super) fn stop(&self) {
        self.stop.cancel();
    }
    pub(super) async fn finish(self, end: CaptureEnd) -> Result<(), CommandError> {
        let stopped = end == CaptureEnd::Stopped;
        let mut first_error = None;
        for task in [self.stdout, self.stderr] {
            match task.await {
                Ok(Ok(())) => {}
                Err(error) if stopped && error.is_cancelled() => {}
                Ok(Err(error)) => {
                    if first_error.is_none() {
                        first_error = Some(CommandError::io(error));
                    }
                }
                Err(error) => {
                    if first_error.is_none() {
                        first_error = Some(CommandError::new(
                            CommandCode::CommandCaptureFailed,
                            error.to_string(),
                        ));
                    }
                }
            }
        }
        first_error.map_or(Ok(()), Err)
    }
}

impl SpoolPaths {
    pub(super) async fn complete(
        self,
        capture: Capture,
        summary: &mut GuidedSummary,
        end: CaptureEnd,
        access: super::GuidedAccess,
    ) -> Result<SpooledPayload, CommandError> {
        if let Err(error) = capture.finish(end).await {
            self.discard().await;
            return Err(error);
        }
        if butler_platform::command_sandbox::isolation_failure_exit(summary.exit_code) {
            let mut prefix = Vec::new();
            File::open(&self.stderr)
                .await
                .map_err(CommandError::io)?
                .take(4096)
                .read_to_end(&mut prefix)
                .await
                .map_err(CommandError::io)?;
            if let Some(reason) =
                butler_platform::command_sandbox::isolation_failure(summary.exit_code, &prefix)
            {
                self.discard().await;
                let mut message = String::from("The command sandbox could not be fully enforced");
                if !reason.is_empty() {
                    message.push_str(": ");
                    message.push_str(&reason);
                }
                return Err(CommandError::new(
                    CommandCode::CommandObservationIsolationUnavailable,
                    message,
                ));
            }
        }
        if access == super::GuidedAccess::ProjectWrite
            && let Err(error) = self.apply_helper_status(summary).await
        {
            self.discard().await;
            return Err(error);
        }
        let result = self.write_payload(summary).await;
        if result.is_err() {
            self.discard().await;
            return result;
        }
        let (stdout_cleanup, stderr_cleanup) = tokio::join!(
            tokio::fs::remove_file(&self.stdout),
            tokio::fs::remove_file(&self.stderr),
        );
        if let Some(error) = stdout_cleanup.err().or_else(|| stderr_cleanup.err()) {
            self.discard().await;
            return Err(CommandError::io(error));
        }
        result
    }

    async fn apply_helper_status(&self, summary: &mut GuidedSummary) -> Result<(), CommandError> {
        if !butler_platform::command_sandbox::execution_timeout_exit(summary.exit_code)
            && !butler_platform::command_sandbox::execution_failure_exit(summary.exit_code)
        {
            return Ok(());
        }
        let mut file = File::open(&self.stderr).await.map_err(CommandError::io)?;
        let size = file.metadata().await.map_err(CommandError::io)?.len();
        file.seek(std::io::SeekFrom::Start(size.saturating_sub(128)))
            .await
            .map_err(CommandError::io)?;
        let mut tail = Vec::new();
        file.take(128)
            .read_to_end(&mut tail)
            .await
            .map_err(CommandError::io)?;
        if butler_platform::command_sandbox::execution_failure(summary.exit_code, &tail) {
            return Err(CommandError::new(
                CommandCode::CommandCaptureFailed,
                "Sandbox execution or output capture failed; the command may have run",
            ));
        }
        if butler_platform::command_sandbox::execution_timeout(summary.exit_code, &tail) {
            let marker_start = tail
                .windows(butler_platform::command_sandbox::EXECUTION_TIMEOUT_MARKER.len())
                .rposition(|bytes| {
                    bytes == butler_platform::command_sandbox::EXECUTION_TIMEOUT_MARKER.as_bytes()
                })
                .ok_or_else(|| CommandError::io(std::io::Error::other("timeout marker missing")))?;
            let line_start = tail
                .get(..marker_start)
                .unwrap_or_default()
                .iter()
                .rposition(|b| *b == b'\n')
                .unwrap_or(marker_start);
            OpenOptions::new()
                .write(true)
                .open(&self.stderr)
                .await
                .map_err(CommandError::io)?
                .set_len(size - tail.len() as u64 + line_start as u64)
                .await
                .map_err(CommandError::io)?;
            summary.timed_out = true;
            summary.exit_code = None;
        }
        Ok(())
    }

    async fn write_payload(&self, summary: &GuidedSummary) -> Result<SpooledPayload, CommandError> {
        let mut payload = exclusive(&self.payload).await?;
        let mut size = 0_u64;
        let header = serde_json::to_vec(summary).map_err(|error| {
            CommandError::new(CommandCode::CommandJsonFailed, error.to_string()).with_source(error)
        })?;
        write_chunk(&mut payload, &mut size, &header).await?;
        write_chunk(&mut payload, &mut size, b"\n--- stdout ---\n").await?;
        let stdout_start = size;
        copy_payload(&self.stdout, &mut payload, &mut size).await?;
        let stdout_len = size - stdout_start;
        write_chunk(&mut payload, &mut size, b"\n--- stderr ---\n").await?;
        let stderr_start = size;
        copy_payload(&self.stderr, &mut payload, &mut size).await?;
        let stderr_len = size - stderr_start;
        payload.flush().await.map_err(CommandError::io)?;
        drop(payload);
        Ok(SpooledPayload {
            path: self.payload.clone(),
            stdout_start,
            stdout_len,
            stderr_start,
            stderr_len,
        })
    }

    pub(super) async fn discard(&self) {
        for path in [&self.stdout, &self.stderr, &self.payload] {
            let _ = tokio::fs::remove_file(path).await;
        }
    }
}

async fn exclusive(path: &Path) -> Result<File, CommandError> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .await
        .map_err(CommandError::io)
}

async fn copy_pipe<R: AsyncRead + Unpin>(
    mut reader: R,
    mut writer: CaptureSink,
    stop: CancellationToken,
) -> std::io::Result<()> {
    let mut decoder = super::decode::Utf8Decoder::default();
    let mut text = String::new();
    let mut bytes = [0_u8; 8192];
    loop {
        let count = tokio::select! {
            count = reader.read(&mut bytes) => count?,
            () = stop.cancelled() => break,
        };
        if count == 0 {
            break;
        }
        decoder.write(bytes.get(..count).unwrap_or_default(), &mut text);
        writer.write_all(text.as_bytes()).await?;
        text.clear();
    }
    decoder.end(&mut text);
    writer.write_all(text.as_bytes()).await?;
    writer.flush().await
}

async fn report_copy<R: AsyncRead + Unpin>(
    reader: R,
    writer: CaptureSink,
    failure: mpsc::Sender<CommandError>,
    stop: CancellationToken,
) -> std::io::Result<()> {
    let result = copy_pipe(reader, writer, stop).await;
    if let Err(error) = &result {
        let _ = failure
            .send(CommandError::new(
                CommandCode::CommandCaptureFailed,
                error.to_string(),
            ))
            .await;
    }
    result
}

async fn copy_payload(path: &Path, payload: &mut File, size: &mut u64) -> Result<(), CommandError> {
    let mut source = File::open(path).await.map_err(CommandError::io)?;
    let mut buffer = [0_u8; 8192];
    loop {
        let count = source.read(&mut buffer).await.map_err(CommandError::io)?;
        if count == 0 {
            return Ok(());
        }
        write_chunk(payload, size, buffer.get(..count).unwrap_or_default()).await?;
    }
}

async fn write_chunk(payload: &mut File, size: &mut u64, bytes: &[u8]) -> Result<(), CommandError> {
    payload.write_all(bytes).await.map_err(CommandError::io)?;
    *size = size.checked_add(bytes.len() as u64).ok_or_else(|| {
        CommandError::new(
            CommandCode::CommandOutputOverflow,
            "Command output length overflowed",
        )
    })?;
    Ok(())
}
