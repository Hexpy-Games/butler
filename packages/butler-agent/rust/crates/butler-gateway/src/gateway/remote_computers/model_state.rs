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
    display_name: String,
    auth_type: ProviderAuthMethod,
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
            Some("chatgpt_oauth") => signed_in,
            _ => false,
        })
        .map(|entry| serde_json::from_value(entry.clone()).map_err(|_| HttpError::Internal))
        .collect::<Result<Vec<ModelOption>, _>>()?;
    // Sign-in can leave the account with no explicit ChatGPT registrations.
    if signed_in
        && !models
            .iter()
            .any(|entry| entry.auth_type == ProviderAuthMethod::ChatGptOauth)
        && let Some(provider) =
            catalog["providers"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|entry| {
                    entry["auth_methods"].as_array().is_some_and(|methods| {
                        methods.iter().any(|method| method == "chatgpt_oauth")
                    })
                })
    {
        for entry in provider["models"].as_array().ok_or(HttpError::Internal)? {
            if registered
                .iter()
                .any(|model| model["model_ref"] == entry["model_ref"])
            {
                continue;
            }
            models.push(ModelOption {
                model_ref: entry["model_ref"]
                    .as_str()
                    .ok_or(HttpError::Internal)?
                    .to_owned(),
                display_name: entry["display_name"]
                    .as_str()
                    .ok_or(HttpError::Internal)?
                    .to_owned(),
                auth_type: ProviderAuthMethod::ChatGptOauth,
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
    desired: &str,
    cancel: CancellationToken,
) -> Result<(), HttpError> {
    let body = serde_json::json!({"model": desired});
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
        Some(_) if !signed_in => ModelState::ChatgptSignIn,
        Some(_) => ModelState::Needed,
        None if available
            .iter()
            .any(|entry| entry.model_ref == remote_default) =>
        {
            ModelState::Ready
        }
        None if wants_chatgpt && !signed_in => ModelState::ChatgptSignIn,
        None => ModelState::Needed,
    }
}
