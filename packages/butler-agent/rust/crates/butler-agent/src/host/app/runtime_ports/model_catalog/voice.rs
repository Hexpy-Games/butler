use super::AppModelCatalog;
use butler_gateway::gateway::{
    AppVoiceCommand, AppVoicePort, ApplicationFuture, GatewayApplicationError,
};
use serde_json::{Value, json};

impl AppVoicePort for AppModelCatalog {
    fn voice(&self, command: AppVoiceCommand) -> ApplicationFuture<Value> {
        let this = self.clone_for_future();
        Box::pin(async move { this.voice_command(command).await })
    }
}

impl AppModelCatalog {
    async fn voice_command(
        &self,
        command: AppVoiceCommand,
    ) -> Result<Value, GatewayApplicationError> {
        match command {
            AppVoiceCommand::Read | AppVoiceCommand::Transcribe { .. } => {
                self.run_voice(command).await
            }
            command => {
                let owner = self.clone_for_future();
                tokio::spawn(async move { owner.run_voice(command).await })
                    .await
                    .map_err(|_| voice_error("voice_worker_failed"))?
            }
        }
    }

    async fn run_voice(&self, command: AppVoiceCommand) -> Result<Value, GatewayApplicationError> {
        let this = self.clone_for_future();
        let root = tokio::task::spawn_blocking(move || this.validated_root())
            .await
            .map_err(|_| voice_error("voice_worker_failed"))??;
        match command {
            AppVoiceCommand::Read => {}
            AppVoiceCommand::Select(value) => self
                .configuration
                .set_voice_model(value)
                .await
                .map_err(voice_error)?,
            AppVoiceCommand::Register(value) => self
                .configuration
                .register_voice_model(value)
                .await
                .map_err(voice_error)?,
            AppVoiceCommand::Unregister(model) => self
                .configuration
                .unregister_voice_model(model)
                .await
                .map_err(voice_error)?,
            AppVoiceCommand::AddCustom(value) => self
                .configuration
                .add_custom_voice_model(value)
                .await
                .map_err(voice_error)?,
            AppVoiceCommand::StartDownload(model) => {
                self.voice.start(&root, &model).await.map_err(voice_error)?;
            }
            AppVoiceCommand::DeleteDownload(model) => {
                if self
                    .voice
                    .delete(&root, &model)
                    .await
                    .map_err(voice_error)?
                {
                    self.configuration
                        .clear_voice_selection(&model)
                        .await
                        .map_err(voice_error)?;
                }
            }
            AppVoiceCommand::Transcribe { model_ref, audio } => {
                let text = self
                    .voice
                    .transcribe(root, &self.configuration, &model_ref, &audio)
                    .await
                    .map_err(voice_error)?;
                return Ok(json!({"text":text}));
            }
        }
        let mut settings = self
            .configuration
            .voice_settings()
            .await
            .map_err(voice_error)?;
        self.voice
            .status(root, &mut settings)
            .await
            .map_err(voice_error)?;
        Ok(settings)
    }
}

fn voice_error(code: &'static str) -> GatewayApplicationError {
    let (status, message) = match code {
        "voice_audio_invalid" => (400, "Invalid WAV."),
        "voice_model_missing" => (404, "Voice model unavailable."),
        "voice_off" => (409, "Voice input is off."),
        "voice_model_changed" => (409, "Voice model changed."),
        "voice_key_rejected" => (400, "Voice key rejected."),
        "voice_provider_failed" => (502, "Voice provider failed."),
        "voice_busy" => (409, "Voice transcription is busy."),
        _ => (500, "Voice worker failed."),
    };
    GatewayApplicationError::Public {
        status,
        code: code.into(),
        message: message.into(),
        source: None,
    }
}
