use super::VoiceEndpoint;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use butler_log::http::{Client, RequestBuilder};
use reqwest::header::HeaderValue;
use serde_json::{Value, json};

pub(super) fn request(
    client: &Client,
    target: &VoiceEndpoint,
    audio: &[u8],
) -> Result<RequestBuilder, &'static str> {
    let base = target
        .base
        .as_deref()
        .unwrap_or("https://generativelanguage.googleapis.com/v1beta")
        .trim_end_matches('/');
    let mut key = HeaderValue::from_str(target.key.as_str()).map_err(|_| "voice_key_rejected")?;
    key.set_sensitive(true);
    Ok(client
        .post(format!("{base}/interactions"))
        .header("x-goog-api-key", key)
        .json(&json!({
            "model": target.model,
            "store": false,
            "input": [{"type":"audio","data":STANDARD.encode(audio),"mime_type":"audio/wav"}]
        })))
}

pub(super) fn text(value: &Value) -> Option<String> {
    let parts = value["steps"]
        .as_array()?
        .iter()
        .filter_map(|step| step["content"].as_array())
        .flatten()
        .filter(|item| item["type"] == "text")
        .filter_map(|item| item["text"].as_str())
        .collect::<Vec<_>>();
    (!parts.is_empty()).then(|| parts.concat())
}
