mod downloads;
mod wav;
pub(in crate::host) mod worker;

use std::path::PathBuf;

use butler_models::models::{
    LOCAL_VOICE_MODELS, ModelConfiguration, VoiceSelection, transcribe_voice,
};
use tokio::sync::Mutex;

use downloads::Slot;

#[derive(Default)]
pub(in crate::host) struct Voice {
    slots: [Slot; LOCAL_VOICE_MODELS.len()],
    local: Mutex<()>,
}

impl Voice {
    pub(in crate::host) async fn transcribe(
        &self,
        root: PathBuf,
        configuration: &ModelConfiguration,
        audio: &[u8],
    ) -> Result<String, &'static str> {
        let pcm = wav::pcm(audio).ok_or("voice_audio_invalid")?;
        if !wav::speech(pcm) {
            return Ok(String::new());
        }
        match configuration.resolve_voice_model().await? {
            VoiceSelection::Off => Err("voice_off"),
            VoiceSelection::Remote(endpoint) => transcribe_voice(&endpoint, audio).await,
            VoiceSelection::Local(model) => {
                let _guard = self.local.try_lock().map_err(|_| "voice_busy")?;
                let model_path =
                    tokio::task::spawn_blocking(move || downloads::ready_path(&root, model))
                        .await
                        .map_err(|_| "voice_worker_failed")??;
                worker::transcribe(&model_path, pcm).await
            }
        }
    }
}
