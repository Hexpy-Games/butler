use super::{Computer, HttpError, relay};
use butler_models::models::ProviderAuthMethod;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(super) enum ModelState {
    Ready,
    ChatgptSignIn,
    #[default]
    Needed,
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct ModelOption {
    pub model_ref: String,
    #[serde(default)]
    display_name: String,
    auth_type: ProviderAuthMethod,
    #[serde(skip)]
    needs_registration: bool,
}

#[derive(Clone, Default, Deserialize, Serialize)]
pub(super) struct ModelStatus {
    #[serde(default)]
    pub default_model: Option<String>,
    #[serde(default)]
    pub applied_model: Option<String>,
    #[serde(default)]
    pub model_state: ModelState,
    #[serde(default)]
    pub models: Vec<ModelOption>,
    #[serde(default)]
    pub chatgpt_signed_in: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sent_credentials: Vec<String>,
}

pub(super) async fn available(
    computer: &Computer,
    sent: &[String],
    cancel: CancellationToken,
) -> Result<(Vec<ModelOption>, bool, String), HttpError> {
    let account = relay::data(
        relay::request(
            computer,
            "GET",
            "/setup/chatgpt-account",
            Vec::new(),
            cancel.clone(),
        )
        .await?,
    )?;
    let signed_in = account["status"] == "signed_in";
    let catalog =
        relay::data(relay::request(computer, "GET", "/model-catalog", Vec::new(), cancel).await?)?;
    let registered = catalog["registered_models"]
        .as_array()
        .ok_or(HttpError::Internal)?;
    let mut models = registered
        .iter()
        .filter(|entry| match entry["auth_type"].as_str() {
            Some("api_key") => entry["credential_id"]
                .as_str()
                .is_some_and(|id| sent.iter().any(|key| key == id)),
            Some("chatgpt_oauth") => signed_in && entry["availability"] == "ready",
            _ => false,
        })
        .map(|entry| serde_json::from_value(entry.clone()).map_err(|_| HttpError::Internal))
        .collect::<Result<Vec<ModelOption>, _>>()?;
    // Plan models the account has not registered yet; `apply` registers the chosen one.
    if signed_in
        && let Some(provider) = catalog["providers"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|entry| entry["provider_id"] == "openai" || entry["id"] == "openai")
    {
        for slug in provider["chatgpt_plan_models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
        {
            let model_ref = format!("openai/{slug}");
            if registered
                .iter()
                .any(|model| model["model_ref"] == model_ref.as_str())
            {
                continue;
            }
            let display_name = provider["models"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|model| model["model_ref"] == model_ref.as_str())
                .and_then(|model| model["display_name"].as_str())
                .unwrap_or(slug)
                .to_owned();
            models.push(ModelOption {
                model_ref,
                display_name,
                auth_type: ProviderAuthMethod::ChatGptOauth,
                needs_registration: true,
            });
        }
    }
    let default = catalog["default_model_ref"]
        .as_str()
        .ok_or(HttpError::Internal)?;
    Ok((models, signed_in, default.to_owned()))
}

pub(super) async fn apply(
    computer: &Computer,
    desired: &ModelOption,
    cancel: CancellationToken,
) -> Result<(), HttpError> {
    if desired.needs_registration {
        let slug = desired
            .model_ref
            .strip_prefix("openai/")
            .ok_or(HttpError::Internal)?;
        let body = serde_json::json!({
            "provider_id": "openai",
            "model_id": slug,
            "auth_type": "chatgpt_oauth",
        });
        relay::data(
            relay::request(
                computer,
                "POST",
                "/model-catalog/registered-models",
                body.to_string().into_bytes(),
                cancel.clone(),
            )
            .await?,
        )?;
    }
    let body = serde_json::json!({"model": desired.model_ref});
    relay::request(
        computer,
        "PATCH",
        "/settings",
        body.to_string().into_bytes(),
        cancel,
    )
    .await
    .and_then(relay::data)
    .map(drop)
}

pub(super) fn state(
    desired: Option<&str>,
    applied: bool,
    available: &[ModelOption],
    signed_in: bool,
    remote_default: &str,
    wants_chatgpt: bool,
) -> ModelState {
    match desired {
        Some(_) if applied => ModelState::Ready,
        Some(model) if !signed_in && !available.iter().any(|entry| entry.model_ref == model) => {
            ModelState::ChatgptSignIn
        }
        None if available
            .iter()
            .any(|entry| entry.model_ref == remote_default && !entry.needs_registration) =>
        {
            ModelState::Ready
        }
        None if wants_chatgpt && !signed_in => ModelState::ChatgptSignIn,
        _ => ModelState::Needed,
    }
}
