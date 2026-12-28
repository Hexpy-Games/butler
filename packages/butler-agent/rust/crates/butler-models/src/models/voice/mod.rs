mod google;
mod openai;
mod xai;

use butler_log::http::{self, Phase, Purpose, RedirectPolicy};
use serde_json::Value;
use std::time::Duration;

pub struct LocalVoiceModel {
    pub model_ref: &'static str,
    pub display_name: &'static str,
    pub file: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

pub const LOCAL_MODELS: [LocalVoiceModel; 2] = [
    LocalVoiceModel {
        model_ref: "local-voice/whisper-turbo",
        display_name: "Whisper Turbo",
        file: "ggml-large-v3-turbo-q5_0.bin",
        bytes: 574_041_195,
        sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
    },
    LocalVoiceModel {
        model_ref: "local-voice/whisper-small",
        display_name: "Whisper Small",
        file: "ggml-small-q5_1.bin",
        bytes: 190_085_487,
        sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
    },
];

pub(super) const PROVIDERS: [(&str, &str, &str); 3] = [
    ("openai/gpt-transcribe", "GPT Transcribe", "OpenAI"),
    ("google/gemini-transcribe-1", "Gemini Transcribe", "Google"),
    (
        "xai/grok-voice-transcribe-2.0",
        "Grok Voice Transcribe",
        "xAI",
    ),
];

pub struct VoiceEndpoint {
    pub(super) provider: String,
    pub(super) model: String,
    pub(super) base: Option<String>,
    pub(super) key: zeroize::Zeroizing<String>,
}

pub async fn transcribe(target: &VoiceEndpoint, audio: &[u8]) -> Result<String, &'static str> {
    const FAILED: &str = "voice_provider_failed";
    let client = http::external(Purpose::provider(&target.provider, "voice_transcription"))
        .redirect(RedirectPolicy::none())
        .no_proxy()
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|_| FAILED)?;
    let request = match target.provider.as_str() {
        "google" => google::request(&client, target, audio)?,
        "xai" => xai::request(&client, target, audio),
        "openai" | "custom-voice" => openai::request(&client, target, audio),
        _ => return Err(FAILED),
    };
    let response = request
        .phase(Phase::current().sensitive())
        .send()
        .await
        .map_err(|_| FAILED)?;
    match response.status().as_u16() {
        401 | 403 => return Err("voice_key_rejected"),
        200..=299 => {}
        _ => return Err(FAILED),
    }
    let value: Value = response.json().await.map_err(|_| FAILED)?;
    let text = if target.provider == "google" {
        google::text(&value)
    } else {
        value["text"].as_str().map(str::to_owned)
    };
    text.filter(|text| target.key.is_empty() || !text.contains(target.key.as_str()))
        .ok_or(FAILED)
}
