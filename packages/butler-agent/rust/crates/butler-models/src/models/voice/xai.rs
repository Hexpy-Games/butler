use super::VoiceEndpoint;
use butler_log::http::{Client, RequestBuilder};

pub(super) fn request(client: &Client, target: &VoiceEndpoint, audio: &[u8]) -> RequestBuilder {
    let base = target.base.as_deref().unwrap_or("https://api.grok.com/v1");
    let base = crate::models::image_gen::versioned_base(base);
    super::openai::multipart(client.post(format!("{base}/stt")), target, audio, false)
}
