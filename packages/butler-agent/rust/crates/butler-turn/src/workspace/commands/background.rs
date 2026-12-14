//! A guided command whose caller holds the process instead of waiting for it.
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;

use butler_platform::background_process::{self, BackgroundProcess};
use tokio::sync::watch;

use super::{CommandError, Commands, GuidedCommandInput};

/// A started background command and the folder it runs in.
pub struct BackgroundStarted {
    pub process: Arc<BackgroundProcess>,
    pub cwd: PathBuf,
    /// The secrets the project-write sweep moved, once the run is cleaned up.
    pub finished: watch::Receiver<Option<Vec<PathBuf>>>,
}

impl Commands {
    /// Starts a guided command with the same preparation and sandbox as a
    /// foreground one, and returns once it is spawned. The owner's close
    /// stops it; its preparation is cleaned up when it exits.
    pub async fn start_background(
        &self,
        input: GuidedCommandInput,
    ) -> Result<BackgroundStarted, CommandError> {
        let (active, shutdown) = self.register()?;
        let since = super::secret_sweep::before_run(&input).await?;
        let (cwd, mut command, invocation) =
            match super::guided::prepare_command(&input, &shutdown, &since).await {
                Ok(prepared) => prepared,
                Err(error) => {
                    let _ = super::secret_sweep::sweep_after(&input, since).await;
                    return Err(error);
                }
            };
        command.stdin(Stdio::piped());
        let process = match BackgroundProcess::start(command) {
            Ok(process) => Arc::new(process),
            Err(error) => {
                super::guided::cleanup_preparation(invocation).await;
                let _ = super::secret_sweep::sweep_after(&input, since).await;
                return Err(CommandError::io(error));
            }
        };
        let pid = process.pid();
        let data = input.butler_data.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let started = butler_platform::instance::process_started_at_ms(pid)?;
            background_process::record(&data, pid, pid, started).ok()
        })
        .await;
        let (send, finished) = watch::channel(None);
        let held = Arc::clone(&process);
        tokio::spawn(async move {
            let _active = active;
            tokio::select! {
                _ = held.wait() => {},
                () = shutdown.cancelled() => {
                    let _ = held.stop().await;
                },
            }
            let data = input.butler_data.clone();
            let _ =
                tokio::task::spawn_blocking(move || background_process::remove(&data, pid)).await;
            super::guided::cleanup_preparation(invocation).await;
            let violations = super::secret_sweep::sweep_after(&input, since)
                .await
                .unwrap_or_else(|error| {
                    eprintln!("Background command sweep failed: {}", error.message());
                    Vec::new()
                });
            let _ = send.send(Some(violations));
        });
        Ok(BackgroundStarted {
            process,
            cwd,
            finished,
        })
    }
}
