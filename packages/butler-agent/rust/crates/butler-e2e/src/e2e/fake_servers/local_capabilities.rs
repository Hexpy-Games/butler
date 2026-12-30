//! Native discovery shapes: Ollama /api/show capabilities, LM Studio v0
//! model type, and llama.cpp /props modalities. Values are synthetic.
use std::time::Duration;

use super::{Body, Response, Seen, Value, json, json_response};

#[derive(Clone, Debug, Default)]
pub struct LocalCapabilities {
    pub ollama: Option<Vec<String>>,
    pub lm_studio: Option<String>,
    pub llama_cpp: Option<bool>,
    pub input_modalities: Option<Vec<String>>,
    pub loaded_context: Option<u64>,
    pub ps_delay: Option<Duration>,
}

pub fn carries_image(body: &Value) -> bool {
    body["messages"].as_array().is_some_and(|messages| {
        messages.iter().any(|message| {
            message["content"]
                .as_array()
                .is_some_and(|parts| parts.iter().any(|part| part["type"] == "image_url"))
        })
    })
}

pub(super) async fn response(cap: &LocalCapabilities, seen: &Seen) -> Option<Response<Body>> {
    let value = match (seen.method.as_str(), seen.path.as_str()) {
        ("POST", "/api/show") => json!({"capabilities":cap.ollama.as_ref()?}),
        ("GET", path) if path.starts_with("/api/v0/models/") => {
            json!({"type":cap.lm_studio.as_ref()?})
        }
        ("GET", "/api/ps") => {
            if let Some(delay) = cap.ps_delay {
                tokio::time::sleep(delay).await;
            }
            json!({"models":[{
                "name":super::LOCAL_MODEL,"model":super::LOCAL_MODEL,"context_length":cap.loaded_context?
            }]})
        }
        ("GET", "/props") => json!({"modalities":{"vision":cap.llama_cpp?}}),
        ("GET", "/v1/models") if cap.input_modalities.is_some() => json!({"data":[{
            "id":super::LOCAL_MODEL,"input_modalities":cap.input_modalities
        }]}),
        _ => return None,
    };
    Some(json_response(200, &value))
}
