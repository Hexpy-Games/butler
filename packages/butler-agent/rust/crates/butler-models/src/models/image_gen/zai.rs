use super::*;
use serde_json::json;

pub(super) fn request(
    client: &butler_log::http::Client,
    r: &ImageGenRequest,
) -> Result<butler_log::http::RequestBuilder, ImageGenError> {
    let base = versioned_base(
        r.target
            .metadata
            .api_base_url
            .as_deref()
            .unwrap_or("https://api.z.ai/api/paas/v4"),
    );
    let mut body = json!({"model":r.target.metadata.model_id,"prompt":r.prompt});
    if let Some(size) = &r.size {
        body["size"] = json!(size);
    }
    if let Some(quality) = &r.quality {
        body["quality"] = json!(quality);
    }
    Ok(client
        .post(format!("{base}/images/generations"))
        .bearer_auth(r.target.api_key.as_str())
        .json(&body))
}
