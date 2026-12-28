use super::voice_model::{FAILED, clear_selection};
use super::{ModelConfiguration, read_object};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Deserialize, Serialize)]
pub(super) struct CustomVoiceModel {
    pub(super) id: String,
    pub(super) display_name: String,
    pub(super) api_base_url: String,
    pub(super) model_id: String,
    pub(super) credential_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    display_name: String,
    api_base_url: String,
    model_id: String,
    api_key: Option<String>,
}

pub(super) fn custom_models(config: &Value) -> Result<Vec<CustomVoiceModel>, &'static str> {
    config
        .pointer("/user/customVoiceModels")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map(Option::unwrap_or_default)
        .map_err(|_| FAILED)
}

impl ModelConfiguration {
    pub async fn add_custom_voice_model(&self, value: Value) -> Result<(), &'static str> {
        let invalid = "voice_model_missing";
        let input: Input = serde_json::from_value(value).map_err(|_| invalid)?;
        let url = reqwest::Url::parse(input.api_base_url.trim())
            .ok()
            .filter(|url| {
                matches!(url.scheme(), "http" | "https")
                    && url.host_str().is_some()
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.query().is_none()
                    && url.fragment().is_none()
            })
            .ok_or(invalid)?;
        let display_name = input.display_name.trim();
        let model_id = input.model_id.trim();
        if display_name.is_empty() || model_id.is_empty() {
            return Err(invalid);
        }
        let guard = self.configuration_writes.acquire_owned().await;
        let config = read_object(&self.data_root.join("butler.config.json")).await;
        let mut models = custom_models(&config)?;
        let key = input.api_key.map(zeroize::Zeroizing::new);
        let credential_id = self
            .store_custom_endpoint_key(
                "custom-voice",
                display_name,
                key.as_ref().map(|key| key.as_str()),
            )
            .await
            .map_err(|_| FAILED)?;
        models.push(CustomVoiceModel {
            id: uuid::Uuid::new_v4().to_string(),
            display_name: display_name.into(),
            api_base_url: url.to_string(),
            model_id: model_id.into(),
            credential_id: credential_id.clone(),
        });
        let result = self
            .write_voice(guard, move |user| {
                user.insert("customVoiceModels".into(), json!(models));
                Ok(())
            })
            .await;
        if result.is_err()
            && let Some(id) = credential_id
        {
            let _guard = self.configuration_writes.acquire().await;
            let (_lock, mut file) = self
                .open_credentials(&self.data_root)
                .await
                .map_err(|_| FAILED)?;
            self.remove_custom_endpoint_key(&mut file, "custom-voice", id)
                .await
                .map_err(|_| FAILED)?;
        }
        result
    }

    pub(super) async fn delete_custom_voice_model(&self, id: &str) -> Result<(), &'static str> {
        let guard = self.configuration_writes.acquire_owned().await;
        let config = read_object(&self.data_root.join("butler.config.json")).await;
        let mut models = custom_models(&config)?;
        let index = models
            .iter()
            .position(|model| model.id == id)
            .ok_or("voice_model_missing")?;
        let model = models.remove(index);
        let reference = format!("custom-voice/{id}");
        let (_lock, mut file) = self
            .open_credentials(&self.data_root)
            .await
            .map_err(|_| FAILED)?;
        self.write_voice(guard, move |user| {
            user.insert("customVoiceModels".into(), json!(models));
            clear_selection(user, &reference);
            Ok(())
        })
        .await?;
        if let Some(id) = model.credential_id {
            self.remove_custom_endpoint_key(&mut file, "custom-voice", id)
                .await
                .map_err(|_| FAILED)?;
        }
        Ok(())
    }
}
