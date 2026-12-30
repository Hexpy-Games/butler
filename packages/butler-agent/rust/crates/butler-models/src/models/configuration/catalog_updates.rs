use std::sync::Arc;

use butler_core::locale::LocaleCollation;
use serde_json::Value;

use super::ModelConfiguration;
use crate::models::{
    ModelCatalogError, ModelCatalogSnapshot, ModelCatalogSnapshotInput, ModelProviderMetadata,
    StaticCatalog,
};

impl ModelConfiguration {
    pub(super) fn registration_snapshot(
        current: Arc<StaticCatalog>,
        generated_at: String,
        collation: &LocaleCollation,
    ) -> Result<ModelCatalogSnapshot, ModelCatalogError> {
        ModelCatalogSnapshot::new(
            current,
            ModelCatalogSnapshotInput {
                configured_local: Vec::new(),
                extra_models: Vec::new(),
                registered_models: Vec::new(),
                credential_views: Vec::new(),
                default_model_ref: None,
                generated_at,
            },
            collation,
        )
    }

    pub fn catalog_revision(&self) -> tokio::sync::watch::Receiver<u64> {
        self.catalog_revision.subscribe()
    }

    /// Saves an applicable publication before making it visible. Call from `spawn_blocking`.
    pub fn replace_catalog(
        &self,
        bytes: &[u8],
        save: impl FnOnce(&[u8]) -> std::io::Result<()>,
    ) -> Result<bool, ModelCatalogError> {
        let registration = self.registration_catalog.upgradable_read();
        let Some(next) = self.catalog.combined(bytes)? else {
            return Ok(false);
        };
        let snapshot =
            Self::registration_snapshot(next.clone(), self.clock.now_iso(), &self.collation)?;
        save(bytes).map_err(|error| ModelCatalogError::Storage {
            message: "Could not save model catalog.",
            source: Box::new(error),
        })?;
        let mut registration = parking_lot::RwLockUpgradableReadGuard::upgrade(registration);
        self.catalog.set(next);
        *registration = Arc::new(snapshot);
        self.catalog_revision
            .send_modify(|value| *value = value.wrapping_add(1));
        Ok(true)
    }

    pub fn image_output_models(&self) -> Vec<ModelProviderMetadata> {
        self.catalog.image_output_models()
    }

    pub fn fresh_default_model(&self) -> String {
        self.catalog
            .default_preset(&Value::Null, &Value::Null)
            .model
    }
}
