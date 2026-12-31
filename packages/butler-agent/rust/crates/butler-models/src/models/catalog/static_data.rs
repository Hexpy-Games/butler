use serde::Deserialize;

use super::presets::StaticProviderEntry;
use super::{ModelPreset, ModelPricing, ModelProviderMetadata, WorkerModelPreset, lookup};
use crate::models::ModelCatalogError;

#[derive(Deserialize)]
pub(crate) struct StaticCatalog {
    pub(crate) updated_at: String,
    pub(super) models: Vec<ModelProviderMetadata>,
    pub(crate) presets: Vec<WorkerModelPreset>,
    pub(in crate::models) providers: Vec<StaticProviderEntry>,
}

impl StaticCatalog {
    pub(crate) fn load() -> Result<Self, ModelCatalogError> {
        let catalog: Self = serde_json::from_str(include_str!("static-catalog.json"))
            .map_err(ModelCatalogError::Catalog)?;
        catalog.checked()
    }

    pub(super) fn checked(mut self) -> Result<Self, ModelCatalogError> {
        for model in &self.models {
            if let Some(capability) = &model.image_output {
                capability.validate()?;
            }
        }
        let preset = self
            .routine_preset(super::DEFAULT_PROVIDER)
            .ok_or_else(|| {
                ModelCatalogError::rejected("Catalog default provider has no routine preset.")
            })?;
        if !lookup::find_model_metadata(Some(&preset.model), &self.models)
            .is_some_and(|model| model.runtime_supported)
        {
            return Err(ModelCatalogError::rejected(
                "Catalog default routine model is unavailable.",
            ));
        }
        for model in &mut self.models {
            if let Some(provider) = self
                .providers
                .iter()
                .find(|p| p.provider_id == model.provider_id)
            {
                model.chat_wire_policy = provider.chat_wire_policy;
            }
        }
        Ok(self)
    }

    /// The provider's static `presets.routine`.
    pub(crate) fn routine_preset(&self, provider_id: &str) -> Option<&ModelPreset> {
        self.providers
            .iter()
            .find(|entry| entry.provider_id == provider_id)
            .map(|entry| &entry.presets.routine)
    }

    /// How the provider bills API-key requests; per token when unlisted.
    pub(crate) fn api_key_billing(&self, provider_id: &str) -> super::ApiKeyBilling {
        self.providers
            .iter()
            .find(|entry| entry.provider_id == provider_id)
            .map_or(super::ApiKeyBilling::PerToken, |entry| {
                entry.api_key_billing
            })
    }

    /// The provider's presets, for the catalog view.
    pub(super) fn provider_presets(&self, provider_id: &str) -> Option<super::ProviderPresets> {
        self.providers
            .iter()
            .find(|entry| entry.provider_id == provider_id)
            .map(|entry| entry.presets.clone())
    }

    /// The static list price of a catalog model ref (or declared alias).
    pub(crate) fn pricing(&self, model_ref: &str) -> Option<ModelPricing> {
        lookup::find_model_metadata(Some(model_ref), &self.models)?.pricing
    }
}
