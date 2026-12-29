use std::{
    ffi::OsStr,
    io::{self, Read, Write},
    path::Path,
    process::{ExitCode, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

pub(in crate::host) const ARGUMENT: &str = "--private-voice-worker";
const FAILED: &str = "voice_worker_failed";
const NO_SPEECH_THRESHOLD: f32 = 0.6;

pub(super) async fn transcribe(model: &Path, pcm: &[u8]) -> Result<String, &'static str> {
    let executable = tokio::task::spawn_blocking(butler_platform::process_names::current_exe)
        .await
        .map_err(|_| FAILED)?
        .map_err(|_| FAILED)?;
    let mut child = Command::new(executable)
        .arg(ARGUMENT)
        .arg(model)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| FAILED)?;
    let mut stdin = child.stdin.take().ok_or(FAILED)?;
    let mut stdout = child.stdout.take().ok_or(FAILED)?;
    let mut output = Vec::new();
    stdin
        .write_all(&(pcm.len() as u64).to_le_bytes())
        .await
        .map_err(|_| FAILED)?;
    stdin.write_all(pcm).await.map_err(|_| FAILED)?;
    let read = stdout.read_to_end(&mut output).await;
    drop(stdin);
    let status = child.wait().await.map_err(|_| FAILED)?;
    read.map_err(|_| FAILED)?;
    if !status.success() {
        return Err(FAILED);
    }
    String::from_utf8(output).map_err(|_| FAILED)
}

pub(in crate::host) fn run(model: &OsStr) -> ExitCode {
    let mut stdin = io::stdin();
    let mut length = [0; 8];
    if stdin.read_exact(&mut length).is_err() {
        return ExitCode::FAILURE;
    }
    let Ok(length) = usize::try_from(u64::from_le_bytes(length)) else {
        return ExitCode::FAILURE;
    };
    let mut pcm = vec![0; length];
    if stdin.read_exact(&mut pcm).is_err() {
        return ExitCode::FAILURE;
    }
    let owner_gone = Arc::new(AtomicBool::new(false));
    let watcher_flag = Arc::clone(&owner_gone);
    std::thread::spawn(move || {
        let _read = stdin.read(&mut [0]);
        watcher_flag.store(true, Ordering::Relaxed);
    });
    let Ok(text) = transcribe_pcm(Path::new(model), &pcm, owner_gone) else {
        return ExitCode::FAILURE;
    };
    let mut stdout = io::stdout().lock();
    if stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
        .is_err()
    {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn transcribe_pcm(
    model: &Path,
    pcm: &[u8],
    owner_gone: Arc<AtomicBool>,
) -> Result<String, whisper_rs::WhisperError> {
    #[cfg(feature = "e2e-fixtures")]
    if let Some(text) = crate::host::faults::voice_text(model, pcm.len(), &owner_gone) {
        return Ok(text);
    }
    whisper_rs::install_logging_hooks();
    let mut context_params = WhisperContextParameters::default();
    context_params.use_gpu(butler_platform::gpu_transcription());
    let context = WhisperContext::new_with_params(model, context_params)?;
    let mut state = context.create_state()?;
    let samples: Vec<f32> = pcm
        .as_chunks::<2>()
        .0
        .iter()
        .map(|bytes| f32::from(i16::from_le_bytes(*bytes)) / 32768.0)
        .collect();
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    let threads = std::thread::available_parallelism().map_or(1, |count| count.get().min(8));
    params.set_n_threads(i32::try_from(threads).unwrap_or(8));
    params.set_language(Some("auto"));
    params.set_translate(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    params.set_print_special(false);
    // whisper-rs casts its stored pointer back to the supplied callback type.
    let abort: Box<dyn FnMut() -> bool> = Box::new(move || owner_gone.load(Ordering::Relaxed));
    params.set_abort_callback_safe(abort);
    state.full(params, &samples)?;
    let mut text = String::new();
    for segment in state.as_iter() {
        if segment.no_speech_probability() > NO_SPEECH_THRESHOLD {
            continue;
        }
        text.push_str(&segment.to_str_lossy()?);
    }
    Ok(text.trim().to_owned())
}
