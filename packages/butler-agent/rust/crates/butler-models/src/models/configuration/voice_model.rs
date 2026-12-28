use super::credentials::{self, CREDENTIALS_FILE, CredentialRecord};
use super::custom_voice_models::{CustomVoiceModel, custom_models};
use super::image_model::{CHATGPT_IMAGE_CREDENTIAL, validate_credential};
use super::{ModelConfiguration, read_object};
use crate::models::ProviderAuthMethod;
use crate::models::voice::{LOCAL_MODELS, LocalVoiceModel, PROVIDERS, VoiceEndpoint};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::sync::OwnedMutexGuard;

const MISSING: &str = "voice_model_missing";
const KEY: &str = "voice_key_rejected";
pub(super) const FAILED: &str = "voice_worker_failed";

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    model_ref: String,
    credential_id: Option<String>,
}

pub enum VoiceSelection {
    Off,
    Local(&'static LocalVoiceModel),
    Remote(VoiceEndpoint),
}

struct Settings {
    config: Value,
    credentials: Vec<CredentialRecord>,
    registered: Vec<Selection>,
    custom: Vec<CustomVoiceModel>,
}

fn default_local_model() -> &'static LocalVoiceModel {
    &LOCAL_MODELS[usize::from(!butler_platform::gpu_transcription())]
}

fn provider(model_ref: &str) -> Option<(&str, &str)> {
    let (id, model) = model_ref.split_once('/')?;
    PROVIDERS
        .iter()
        .any(|(reference, _, _)| *reference == model_ref)
        .then_some((id, model))
}

fn registrations(config: &Value) -> Result<Vec<Selection>, &'static str> {
    config
        .pointer("/user/voiceModels")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map(Option::unwrap_or_default)
        .map_err(|_| FAILED)
}

impl Settings {
    fn credential(&self, provider: &str, id: Option<&str>) -> Option<&CredentialRecord> {
        self.credentials.iter().find(|key| {
            key.provider_id == provider
                && Some(key.id.as_str()) == id
                && key.id != CHATGPT_IMAGE_CREDENTIAL
        })
    }

    fn validate(&self, provider: &str, id: Option<&str>) -> Result<(), &'static str> {
        validate_credential(
            self.credentials.iter().map(|key| {
                (
                    key.id.as_str(),
                    key.provider_id.as_str(),
                    ProviderAuthMethod::ApiKey,
                )
            }),
            provider,
            id,
        )
        .map_err(|_| KEY)
    }

    fn custom(&self, model_ref: &str) -> Option<&CustomVoiceModel> {
        let id = model_ref.strip_prefix("custom-voice/")?;
        self.custom.iter().find(|model| model.id == id)
    }

    fn off(&self) -> bool {
        self.config.pointer("/user/voiceModel/enabled") == Some(&Value::Bool(false))
    }

    fn selected(&self) -> (Selection, bool) {
        let selected = self
            .config
            .pointer("/user/voiceModel")
            .cloned()
            .and_then(|value| serde_json::from_value::<Selection>(value).ok())
            .filter(|selected| {
                let reference = selected.model_ref.as_str();
                let id = selected.credential_id.as_deref();
                if let Some((provider, _)) = provider(reference) {
                    self.registered
                        .iter()
                        .any(|model| model.model_ref == reference)
                        && self.credential(provider, id).is_some()
                } else if let Some(model) = self.custom(reference) {
                    model.credential_id.as_deref() == id
                        && (id.is_none() || self.credential("custom-voice", id).is_some())
                } else {
                    LOCAL_MODELS
                        .iter()
                        .any(|model| model.model_ref == reference)
                }
            });
        if let Some(selected) = selected {
            return (selected, false);
        }
        (
            Selection {
                model_ref: default_local_model().model_ref.into(),
                credential_id: None,
            },
            true,
        )
    }

    fn credentials(&self, provider: &str, custom_id: Option<&str>) -> Vec<Value> {
        self.credentials
            .iter()
            .filter(|key| {
                key.provider_id == provider
                    && (provider != "custom-voice" || Some(key.id.as_str()) == custom_id)
            })
            .map(|key| {
                json!({
                    "id":key.id,"label":key.label,"masked_value":key.masked_value,
                    "auth_type":"api_key","selectable":true,"reason":null
                })
            })
            .collect()
    }
}

impl ModelConfiguration {
    async fn read_voice(&self) -> Result<Settings, &'static str> {
        let config_path = self.data_root.join("butler.config.json");
        let credential_path = self.data_root.join(CREDENTIALS_FILE);
        let (config, credentials) =
            tokio::join!(read_object(&config_path), read_object(&credential_path));
        Ok(Settings {
            registered: registrations(&config)?,
            custom: custom_models(&config)?,
            config,
            credentials: credentials::read(
                &credentials,
                &self.registration_catalog,
                self.clock.as_ref(),
            ),
        })
    }

    pub async fn voice_settings(&self) -> Result<Value, &'static str> {
        let settings = self.read_voice().await?;
        let (selected, is_default) = settings.selected();
        let off = settings.off();
        let mut models = LOCAL_MODELS
            .iter()
            .map(|model| {
                json!({
                    "model_ref":model.model_ref,"display_name":model.display_name,
                    "provider_id":"local-voice","provider_label":"Local","bytes":model.bytes,
                    "credentials":[],"state":"missing","bytes_done":0,
                    "recommended":model.model_ref == default_local_model().model_ref
                })
            })
            .collect::<Vec<_>>();
        let account = self.chatgpt_account().await.map_err(|_| FAILED)?;
        for (reference, name, label) in PROVIDERS {
            let (id, _) = provider(reference).ok_or(MISSING)?;
            let mut keys = settings.credentials(id, None);
            if id == "openai" && account.status != super::chatgpt::ChatGptAccountStatus::SignedOut {
                keys.push(json!({"id":CHATGPT_IMAGE_CREDENTIAL,"label":account.label,
                    "masked_value":"","auth_type":"chatgpt_oauth","selectable":false,"reason":"chatgpt_sign_in"}));
            }
            models.push(
                json!({"model_ref":reference,"display_name":name,"provider_id":id,
                "provider_label":label,"bytes":null,"credentials":keys,"state":null,"bytes_done":0,
                "recommended":false}),
            );
        }
        let mut registered = settings
            .registered
            .iter()
            .map(|model| model.model_ref.clone())
            .collect::<Vec<_>>();
        for model in &settings.custom {
            let reference = format!("custom-voice/{}", model.id);
            models.push(
                json!({"model_ref":reference,"display_name":model.display_name,
                "provider_id":"custom-voice","provider_label":"Custom","bytes":null,
                "credentials":settings.credentials("custom-voice", model.credential_id.as_deref()),
                "state":null,"bytes_done":0,"recommended":false}),
            );
            registered.push(reference);
        }
        Ok(
            json!({"enabled":!off,"selected":(!off).then_some(selected.model_ref),
            "is_default":!off && is_default,"models":models,"registered":registered}),
        )
    }

    pub async fn set_voice_model(&self, input: Value) -> Result<(), &'static str> {
        let guard = self.configuration_writes.acquire_owned().await;
        let value = if input == json!({"enabled":false}) {
            input
        } else {
            let mut selection: Selection = serde_json::from_value(input).map_err(|_| MISSING)?;
            let settings = self.read_voice().await?;
            let reference = selection.model_ref.as_str();
            if let Some((provider, _)) = provider(reference) {
                let registration = settings
                    .registered
                    .iter()
                    .find(|model| model.model_ref == reference)
                    .ok_or(MISSING)?;
                if selection.credential_id.is_none() {
                    selection
                        .credential_id
                        .clone_from(&registration.credential_id);
                }
                settings.validate(provider, selection.credential_id.as_deref())?;
            } else if let Some(model) = settings.custom(reference) {
                if selection.credential_id.is_some()
                    && selection.credential_id != model.credential_id
                {
                    return Err(KEY);
                }
                selection.credential_id.clone_from(&model.credential_id);
                if let Some(id) = selection.credential_id.as_deref() {
                    settings.validate("custom-voice", Some(id))?;
                }
            } else if !LOCAL_MODELS
                .iter()
                .any(|model| model.model_ref == reference)
            {
                return Err(MISSING);
            } else if selection.credential_id.is_some() {
                return Err(KEY);
            }
            json!(selection)
        };
        self.write_voice(guard, move |user| {
            user.insert("voiceModel".into(), value);
            Ok(())
        })
        .await
    }

    pub async fn register_voice_model(&self, input: Value) -> Result<(), &'static str> {
        let registration: Selection = serde_json::from_value(input).map_err(|_| MISSING)?;
        let (provider, _) = provider(&registration.model_ref).ok_or(MISSING)?;
        let guard = self.configuration_writes.acquire_owned().await;
        let settings = self.read_voice().await?;
        settings.validate(provider, registration.credential_id.as_deref())?;
        self.write_voice(guard, move |user| {
            let mut models = settings.registered;
            models.retain(|model| model.model_ref != registration.model_ref);
            models.push(registration);
            user.insert("voiceModels".into(), json!(models));
            Ok(())
        })
        .await
    }

    pub async fn clear_voice_selection(&self, model_ref: &str) -> Result<(), &'static str> {
        let guard = self.configuration_writes.acquire_owned().await;
        let model_ref = model_ref.to_owned();
        self.write_voice(guard, move |user| {
            clear_selection(user, &model_ref);
            Ok(())
        })
        .await
    }

    pub async fn unregister_voice_model(&self, model_ref: String) -> Result<(), &'static str> {
        if let Some(id) = model_ref.strip_prefix("custom-voice/") {
            return self.delete_custom_voice_model(id).await;
        }
        provider(&model_ref).ok_or(MISSING)?;
        let guard = self.configuration_writes.acquire_owned().await;
        let mut models = self.read_voice().await?.registered;
        models.retain(|model| model.model_ref != model_ref);
        self.write_voice(guard, move |user| {
            user.insert("voiceModels".into(), json!(models));
            clear_selection(user, &model_ref);
            Ok(())
        })
        .await
    }

    pub async fn resolve_voice_model(&self) -> Result<VoiceSelection, &'static str> {
        let settings = self.read_voice().await?;
        if settings.off() {
            return Ok(VoiceSelection::Off);
        }
        let (selected, _) = settings.selected();
        if let Some(model) = LOCAL_MODELS
            .iter()
            .find(|model| model.model_ref == selected.model_ref)
        {
            return Ok(VoiceSelection::Local(model));
        }
        let (provider, model, base) = if let Some(custom) = settings.custom(&selected.model_ref) {
            (
                "custom-voice",
                custom.model_id.as_str(),
                Some(custom.api_base_url.clone()),
            )
        } else {
            let (provider, model) = provider(&selected.model_ref).ok_or(MISSING)?;
            let base = if provider == "openai" {
                self.environment.openai_base_url.clone()
            } else {
                self.environment
                    .hosted_provider_base_urls
                    .get(provider)
                    .cloned()
            };
            (provider, model, base)
        };
        let key = match selected.credential_id.as_deref() {
            Some(id) => {
                let key = settings.credential(provider, Some(id)).ok_or(KEY)?;
                self.credential_secret(&self.data_root, key)
                    .await
                    .map_err(|_| KEY)?
                    .into_zeroizing()
            }
            None => zeroize::Zeroizing::new(String::new()),
        };
        Ok(VoiceSelection::Remote(VoiceEndpoint {
            provider: provider.into(),
            model: model.into(),
            base,
            key,
        }))
    }

    pub(super) async fn write_voice(
        &self,
        guard: OwnedMutexGuard<()>,
        update: impl FnOnce(&mut Map<String, Value>) -> Result<(), &'static str> + Send + 'static,
    ) -> Result<(), &'static str> {
        let path = self.data_root.join("butler.config.json");
        tokio::task::spawn_blocking(move || {
            let _guard = guard;
            let _lock = butler_core::configuration::lock_file(&path).map_err(|_| FAILED)?;
            let mut config =
                butler_core::configuration::read_json_object(&path).map_err(|_| FAILED)?;
            update(butler_core::json::object_field_mut(
                butler_core::json::object_mut(&mut config),
                "user",
            ))?;
            butler_core::configuration::write_json_atomic(&path, &config).map_err(|_| FAILED)
        })
        .await
        .map_err(|_| FAILED)?
    }
}

pub(super) fn clear_selection(user: &mut Map<String, Value>, model_ref: &str) {
    if user
        .get("voiceModel")
        .and_then(|value| value["model_ref"].as_str())
        == Some(model_ref)
    {
        user.remove("voiceModel");
    }
}
