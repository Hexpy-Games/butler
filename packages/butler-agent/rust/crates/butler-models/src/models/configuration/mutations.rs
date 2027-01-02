//! Source-compatible configuration mutations with owned temporary files.

mod local;

use std::{io::Write, path::Path};

use serde_json::{Value, json};

use super::super::catalog::{hosted_provider, normalize_display_label};
use super::credential_admin::{CredentialDraft, CredentialError};
use super::{ModelConfiguration, array, read_object_sync};
use crate::models::{
    CredentialView, LocalModelPlatform, LocalModelSource, ModelCatalogError, ModelCatalogSnapshot,
    ProviderAuthMethod, RegisteredHostedModelConfig, normalize_registered_hosted_model,
};

#[derive(Clone)]
pub struct LocalModelMutation {
    pub server_url: String,
    pub api_key: Option<String>,
    pub platform: LocalModelPlatform,
    pub model_id: String,
    pub display_name: Option<String>,
    pub context_window_tokens: Option<f64>,
    pub max_output_tokens: Option<f64>,
    pub reasoning_budget_ratio: Option<f64>,
    /// Outer None preserves the declaration; Some(None) clears it.
    pub image_input: Option<Option<bool>>,
    /// Outer None keeps the saved limit; Some(None) clears it.
    pub response_timeout_ms: Option<Option<u64>>,
    pub source: LocalModelSource,
}

pub struct HostedModelMutation {
    pub provider_id: String,
    pub model_id: String,
    pub auth_type: ProviderAuthMethod,
    pub credential_id: Option<String>,
    pub api_key: Option<String>,
    pub credential_label: Option<String>,
    pub display_name: Option<String>,
    pub api_base_url: Option<String>,
    pub auth_profile: Option<String>,
}

pub struct ProviderCredentialMutation {
    pub provider_id: String,
    pub api_key: String,
    pub label: Option<String>,
    pub credential_id: Option<String>,
}

impl ModelConfiguration {
    pub async fn upsert_provider_credential(
        &self,
        input: &ProviderCredentialMutation,
        root: Option<&Path>,
    ) -> Result<CredentialView, ModelCatalogError> {
        let _write = self.configuration_writes.acquire().await;
        let root = root.unwrap_or(&self.data_root);
        self.upsert_credential_locked(input, root).await
    }

    pub async fn register_hosted_model(
        &self,
        input: &HostedModelMutation,
        root: Option<&Path>,
    ) -> Result<RegisteredHostedModelConfig, ModelCatalogError> {
        self.save_hosted_model(None, input, root)
            .await
            .map(|(model, _)| model)
    }

    pub async fn update_hosted_model(
        &self,
        lookup: &str,
        input: &HostedModelMutation,
        root: Option<&Path>,
    ) -> Result<(RegisteredHostedModelConfig, String), ModelCatalogError> {
        self.save_hosted_model(Some(lookup), input, root).await
    }

    async fn save_hosted_model(
        &self,
        lookup: Option<&str>,
        input: &HostedModelMutation,
        root: Option<&Path>,
    ) -> Result<(RegisteredHostedModelConfig, String), ModelCatalogError> {
        let _write = self.configuration_writes.acquire().await;
        let root = root.unwrap_or(&self.data_root);
        let path = root.join("butler.config.json");
        let known = self.registration_catalog();
        let model_ref = available_hosted_ref(input, &known)?;
        let now = self.clock.now_iso();
        if lookup.is_some() {
            let config = super::read_object(&path).await;
            let current = normalized_registered(&config, &known, &now);
            hosted_index(&current, lookup, &model_ref)?;
        }
        let mut credential_id = input
            .credential_id
            .as_deref()
            .and_then(clean)
            .map(str::to_owned);
        if input.auth_type == ProviderAuthMethod::ApiKey {
            credential_id = Some(
                self.ensure_credential(input, root, credential_id, &known)
                    .await?,
            );
        }
        let _change = lock_config(root).await?;
        let mut config = read_object_sync(&path);
        let raw = json!({
            "provider_id":input.provider_id, "model_id":input.model_id,
            "auth_type":input.auth_type, "credential_id":credential_id,
            "display_name":input.display_name, "api_base_url":input.api_base_url,
            "auth_profile":input.auth_profile
        });
        let mut model = normalize_registered_hosted_model(&raw, &known, &now)
            .ok_or_else(|| error("Provider model is not available for registration."))?;
        if input.api_base_url.as_deref().and_then(clean).is_some() && model.api_base_url.is_none() {
            return Err(error("Provider API base URL must be a valid http(s) URL."));
        }
        let mut current = normalized_registered(&config, &known, &now);
        let previous_ref = if let Some(index) = hosted_index(&current, lookup, &model.model_ref)? {
            model.created_at.clone_from(&current[index].created_at);
            std::mem::replace(&mut current[index], model.clone()).model_ref
        } else {
            current.push(model.clone());
            String::new()
        };
        set_models_array(
            &mut config,
            "registered",
            serde_json::to_value(current).map_err(json_error)?,
        );
        write_json(&path, &config)?;
        self.refresh_quota_configuration().await?;
        Ok((model, previous_ref))
    }

    pub async fn delete_hosted_model(
        &self,
        lookup: &str,
        root: Option<&Path>,
    ) -> Result<RegisteredHostedModelConfig, ModelCatalogError> {
        let _write = self.configuration_writes.acquire().await;
        let root = root.unwrap_or(&self.data_root);
        let _change = lock_config(root).await?;
        let mut config = read_object_sync(&root.join("butler.config.json"));
        let now = self.clock.now_iso();
        let known = self.registration_catalog();
        let mut current = normalized_registered(&config, &known, &now);
        let lookup = butler_core::public_text::trim_js_whitespace(lookup);
        let previous = current
            .iter()
            .find(|value| value.model_ref == lookup || value.model_id == lookup)
            .cloned()
            .ok_or_else(|| error("Hosted model is not registered."))?;
        current.retain(|value| value.model_ref != previous.model_ref);
        set_models_array(
            &mut config,
            "registered",
            serde_json::to_value(current).map_err(json_error)?,
        );
        write_json(&root.join("butler.config.json"), &config)?;
        self.refresh_quota_configuration().await?;
        Ok(previous)
    }

    /// Saves `input.api_key`: under `input.credential_id` when that is a
    /// saved key of the same provider (its name and dates kept unless a
    /// label is given), else as a new key. Runs under the write lock.
    pub(super) async fn upsert_credential_locked(
        &self,
        input: &ProviderCredentialMutation,
        root: &Path,
    ) -> Result<CredentialView, ModelCatalogError> {
        let provider_id =
            hosted_provider(&input.provider_id).ok_or_else(|| error("Unsupported provider."))?;
        let secret = clean(&input.api_key).ok_or_else(|| error("Provider API key is required."))?;
        let (_lock, mut file) = self.open_credentials(root).await.map_err(catalog_error)?;
        let known = self.registration_catalog();
        let records = file.records(&known, self.clock.as_ref());
        let previous = input
            .credential_id
            .as_deref()
            .and_then(clean)
            .and_then(|id| records.iter().find(|record| record.id == id));
        if previous.is_some_and(|record| record.provider_id != provider_id) {
            return Err(error(
                "Credential provider does not match the selected provider.",
            ));
        }
        let provider_label = known
            .view()
            .models
            .iter()
            .find(|model| model.provider_id == provider_id)
            .map_or_else(|| provider_id.clone(), |model| model.provider_label.clone());
        let label = normalize_display_label(
            input.label.clone().map(Value::String).as_ref(),
            previous.map_or(provider_label.as_str(), |record| record.label.as_str()),
        );
        let draft = CredentialDraft {
            id: previous.map_or_else(
                || format!("cred_{}", uuid::Uuid::new_v4()),
                |record| record.id.clone(),
            ),
            provider_id,
            label,
            created_at: previous
                .map_or_else(|| self.clock.now_iso(), |record| record.created_at.clone()),
        };
        self.write_credential(
            root,
            &mut file,
            draft,
            secret,
            previous.map(|record| &record.home),
        )
        .await
        .map_err(catalog_error)
    }

    /// The credential a hosted model registration names, or a new one
    /// saved from its API key.
    async fn ensure_credential(
        &self,
        input: &HostedModelMutation,
        root: &Path,
        credential_id: Option<String>,
        known: &ModelCatalogSnapshot,
    ) -> Result<String, ModelCatalogError> {
        let (_lock, mut file) = self.open_credentials(root).await.map_err(catalog_error)?;
        if let Some(id) = credential_id {
            let records = file.records(known, self.clock.as_ref());
            let valid = records
                .iter()
                .any(|record| record.id == id && record.provider_id == input.provider_id);
            if valid {
                return Ok(id);
            }
            return Err(error("Provider API key credential is not registered."));
        }
        let secret = input
            .api_key
            .as_deref()
            .and_then(clean)
            .ok_or_else(|| error("Provider API key is required."))?;
        let draft = CredentialDraft {
            id: format!("cred_{}", uuid::Uuid::new_v4()),
            provider_id: input.provider_id.clone(),
            label: input
                .credential_label
                .as_deref()
                .and_then(clean)
                .unwrap_or(&input.provider_id)
                .to_owned(),
            created_at: self.clock.now_iso(),
        };
        let view = self
            .write_credential(root, &mut file, draft, secret, None)
            .await
            .map_err(catalog_error)?;
        Ok(view.id)
    }
}

fn hosted_index(
    current: &[RegisteredHostedModelConfig],
    lookup: Option<&str>,
    model_ref: &str,
) -> Result<Option<usize>, ModelCatalogError> {
    let matching_ref = current
        .iter()
        .position(|value| value.model_ref == model_ref);
    let Some(lookup) = lookup else {
        return Ok(matching_ref);
    };
    let lookup = butler_core::public_text::trim_js_whitespace(lookup);
    let index = current
        .iter()
        .position(|value| value.model_ref == lookup || value.model_id == lookup)
        .ok_or_else(|| error("Hosted model is not registered."))?;
    if matching_ref.is_some_and(|other| other != index) {
        return Err(error("This model is already registered."));
    }
    Ok(Some(index))
}

fn available_hosted_ref(
    input: &HostedModelMutation,
    known: &ModelCatalogSnapshot,
) -> Result<String, ModelCatalogError> {
    if input.auth_type != ProviderAuthMethod::ApiKey && input.provider_id != "openai" {
        return Err(error(
            "Browser OAuth is only supported for OpenAI Codex auth.",
        ));
    }
    let model_id = butler_core::public_text::trim_js_whitespace(&input.model_id);
    let requested = format!("{}/{}", input.provider_id, model_id);
    known
        .find_static_model_metadata(Some(&requested))
        .or_else(|| known.find_static_model_metadata(Some(model_id)))
        .filter(|model| {
            model.provider_id == input.provider_id
                && model.runtime_supported
                && !model.is_image_output()
        })
        .map(|model| model.model_ref)
        .ok_or_else(|| error("Provider model is not available for registration."))
}

pub(super) fn normalized_registered(
    config: &Value,
    known: &ModelCatalogSnapshot,
    now: &str,
) -> Vec<RegisteredHostedModelConfig> {
    let mut seen = std::collections::HashSet::new();
    array(config.pointer("/models/registered"))
        .iter()
        .filter_map(|value| normalize_registered_hosted_model(value, known, now))
        .filter(|value| seen.insert(value.model_ref.clone()))
        .collect()
}

pub(super) fn set_models_array(config: &mut Value, key: &str, value: Value) {
    let root = butler_core::json::object_mut(config);
    butler_core::json::object_field_mut(root, "models").insert(key.into(), value);
}

pub(super) fn write_json(path: &Path, value: &Value) -> Result<(), ModelCatalogError> {
    let parent = path
        .parent()
        .ok_or_else(|| error("Model configuration path is invalid."))?;
    std::fs::create_dir_all(parent).map_err(io_error)?;
    let mut bytes = serde_json::to_vec_pretty(value).map_err(json_error)?;
    bytes.push(b'\n');
    butler_platform::secure_fs::replace_private(
        path,
        |file| file.write_all(&bytes).map_err(io_error),
        io_error,
    )
}

/// A key operation's failure as the model catalog reports it.
pub(super) fn catalog_error(failure: CredentialError) -> ModelCatalogError {
    match failure {
        CredentialError::File(inner) => inner,
        CredentialError::Store(source) => ModelCatalogError::Storage {
            message: "The API key could not be kept in the credential store.",
            source: source.into(),
        },
        other => ModelCatalogError::rejected(other.to_string()),
    }
}

fn clean(value: &str) -> Option<&str> {
    let value = butler_core::public_text::trim_js_whitespace(value);
    (!value.is_empty()).then_some(value)
}
fn error(message: &'static str) -> ModelCatalogError {
    ModelCatalogError::rejected(message)
}
fn io_error(source: std::io::Error) -> ModelCatalogError {
    ModelCatalogError::Storage {
        message: "Model configuration could not be written.",
        source: source.into(),
    }
}
pub(super) fn json_error(source: serde_json::Error) -> ModelCatalogError {
    ModelCatalogError::Storage {
        message: "Model configuration could not be serialized.",
        source: source.into(),
    }
}

/// The same sibling gate used by CLI and gateway configuration updates.
pub(super) async fn lock_config(
    root: &Path,
) -> Result<butler_platform::secrets::ChangeLock, ModelCatalogError> {
    butler_core::configuration::lock_file_async(&root.join("butler.config.json"))
        .await
        .map_err(|source| ModelCatalogError::Storage {
            message: "Model configuration could not be locked.",
            source: source.into(),
        })
}
