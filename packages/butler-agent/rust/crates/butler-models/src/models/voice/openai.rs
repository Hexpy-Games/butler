use super::VoiceEndpoint;
use butler_log::http::{Client, RequestBuilder};

pub(super) fn request(client: &Client, target: &VoiceEndpoint, audio: &[u8]) -> RequestBuilder {
    let base = crate::models::image_gen::versioned_base(
        target
            .base
            .as_deref()
            .unwrap_or("https://api.openai.com/v1"),
    );
    multipart(
        client.post(format!("{base}/audio/transcriptions")),
        target,
        audio,
        true,
    )
}

pub(super) fn multipart(
    builder: RequestBuilder,
    target: &VoiceEndpoint,
    audio: &[u8],
    response_format: bool,
) -> RequestBuilder {
    let boundary = format!("butler-{}", uuid::Uuid::new_v4());
    let mut body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\n{}\r\n",
        target.model
    )
    .into_bytes();
    if response_format {
        body.extend_from_slice(format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"response_format\"\r\n\r\njson\r\n"
        ).as_bytes());
    }
    body.extend_from_slice(format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"speech.wav\"\r\nContent-Type: audio/wav\r\n\r\n"
    ).as_bytes());
    body.extend_from_slice(audio);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let builder = if target.key.is_empty() {
        builder
    } else {
        builder.bearer_auth(target.key.as_str())
    };
    builder
        .header(
            "content-type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body)
}
