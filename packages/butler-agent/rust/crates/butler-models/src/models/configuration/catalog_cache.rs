//! Reuse catalog construction, after every caller has read fresh file facts.
use std::{collections::VecDeque, sync::Arc};

use parking_lot::Mutex;
use serde_json::json;

use butler_core::locale::LocaleCollation;

use crate::models::{
    ModelCatalogError, ModelCatalogSnapshot, ModelCatalogSnapshotInput, StaticCatalog,
};

const CACHE_ENTRIES: usize = 8;
const KEY_BYTES: usize = 4 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Cache(Mutex<VecDeque<(String, Arc<ModelCatalogSnapshot>)>>);

impl Cache {
    pub(super) fn snapshot(
        &self,
        current: Arc<StaticCatalog>,
        input: ModelCatalogSnapshotInput,
        collation: &LocaleCollation,
    ) -> Result<ModelCatalogSnapshot, ModelCatalogError> {
        // The collation is fixed for this owner. Include every dynamic construction fact,
        // preserving field order; only observation time is request-owned.
        let key = butler_core::json::stringify(&json!({
            "catalog":current.updated_at,
            "configured_local":input.configured_local,
            "extra_models":input.extra_models,
            "registered_models":input.registered_models,
            "agy_models":butler_turn::btcc::agy_models(),
            "credential_views":input.credential_views,
            "default_model_ref":input.default_model_ref,
        }))
        .map_err(ModelCatalogError::CatalogJson)?;
        let mut cache = self.0.lock();
        if let Some(index) = cache.iter().position(|(old, _)| old == &key)
            && let Some((key, snapshot)) = cache.remove(index)
        {
            let result = snapshot.with_generated_at(input.generated_at);
            cache.push_back((key, snapshot));
            return Ok(result);
        }
        let snapshot = ModelCatalogSnapshot::new(current, input, collation)?;
        if key.len() <= KEY_BYTES {
            let retained =
                Arc::new(snapshot.with_generated_at(snapshot.view().generated_at.clone()));
            if cache.len() >= CACHE_ENTRIES {
                cache.pop_front();
            }
            cache.push_back((key, retained));
        }
        Ok(snapshot)
    }
}
