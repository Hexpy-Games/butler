mod downloads;
mod wav;

use std::path::{Path, PathBuf};

use butler_models::models::{ModelConfiguration, VoiceSelection, voice};
use tokio::sync::Mutex;

use downloads::Slot;

#[derive(Default)]
pub(in crate::host) struct Voice {
    slots: [Slot; voice::LOCAL_MODELS.len()],
    local: Mutex<()>,
}

impl Voice {
    pub(in crate::host) async fn transcribe(
        &self,
        root: PathBuf,
        configuration: &ModelConfiguration,
        model_ref: &str,
        audio: &[u8],
    ) -> Result<String, &'static str> {
        let speech = wav::speech(wav::pcm(audio).ok_or("voice_audio_invalid")?);
        if !speech {
            return Ok(String::new());
        }
        match configuration.resolve_voice_model(model_ref).await? {
            VoiceSelection::Off => Err("voice_off"),
            VoiceSelection::Remote(endpoint) => voice::transcribe(&endpoint, audio).await,
            VoiceSelection::Local(model) => {
                let _guard = self.local.try_lock().map_err(|_| "voice_busy")?;
                let model_path =
                    tokio::task::spawn_blocking(move || downloads::ready_path(&root, model))
                        .await
                        .map_err(|_| "voice_worker_failed")??;
                transcribe_local(&model_path, audio)
            }
        }
    }
}

fn transcribe_local(_model_path: &Path, _audio: &[u8]) -> Result<String, &'static str> {
    Err("voice_worker_failed")
}
