use std::collections::{HashMap, HashSet};

use chrono::DateTime;
use serde::Deserialize;
use serde_json::{Map, Value};

use super::{ModelCatalogError, ModelProviderMetadata, ReasoningEffort, StaticCatalog};
use super::{WorkerModelPreset, presets::StaticProviderEntry};

const FORMAT: u64 = 1;
/// What this build can run. A row whose `requires` is higher needs a newer Butler.
const LEVEL: u64 = 1;

pub(crate) fn combine(
    app: &StaticCatalog,
    current: &StaticCatalog,
    bytes: &[u8],
) -> Result<Option<StaticCatalog>, ModelCatalogError> {
    let file: Map<String, Value> = serde_json::from_slice(bytes)
        .map_err(|_| ModelCatalogError::rejected("Invalid catalog JSON object."))?;
    if file.get("format").and_then(Value::as_u64) != Some(FORMAT) {
        return Err(ModelCatalogError::rejected("Unsupported catalog format."));
    }
    let updated_at = file
        .get("updated_at")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let date = DateTime::parse_from_rfc3339(updated_at)
        .map_err(|_| ModelCatalogError::rejected("Invalid catalog date."))?;
    let current_date = DateTime::parse_from_rfc3339(&current.updated_at)
        .map_err(|_| ModelCatalogError::rejected("Invalid current catalog date."))?;
    if date <= current_date {
        return Ok(None);
    }

    let rows = |key: &str| {
        file.get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
    };
    let models = combine_models(app, rows("models"));
    let models_by_ref: HashMap<_, _> = models
        .iter()
        .map(|row| (row.model_ref.as_str(), row))
        .collect();
    let usable = |model: &str, effort: ReasoningEffort| {
        models_by_ref.get(model).is_some_and(|row| {
            row.runtime_supported && !row.is_image_output() && row.supports_preset_effort(effort)
        })
    };
    let providers = app
        .providers
        .iter()
        .map(|built_in| {
            rows("providers")
                .find(|row| row["provider_id"].as_str() == Some(&built_in.provider_id))
                .and_then(|row| StaticProviderEntry::deserialize(row).ok())
                .filter(|entry| {
                    let presets = &entry.presets;
                    std::iter::once(&presets.routine)
                        .chain(presets.planning.as_ref())
                        .chain(presets.browsing.as_ref())
                        .all(|preset| usable(&preset.model, preset.effort))
                })
                .unwrap_or_else(|| built_in.clone())
        })
        .collect();
    let presets = app
        .presets
        .iter()
        .map(|built_in| {
            rows("presets")
                .find(|row| row["provider_id"].as_str() == Some(&built_in.provider_id))
                .and_then(|row| WorkerModelPreset::deserialize(row).ok())
                .filter(|entry| {
                    [&entry.deep_work, &entry.routine_work]
                        .iter()
                        .all(|rule| usable(&rule.model, rule.reasoning_effort))
                })
                .unwrap_or_else(|| built_in.clone())
        })
        .collect();

    StaticCatalog {
        updated_at: updated_at.to_owned(),
        models,
        providers,
        presets,
    }
    .checked()
    .map(Some)
}

fn combine_models<'a>(
    app: &StaticCatalog,
    rows: impl Iterator<Item = &'a Value>,
) -> Vec<ModelProviderMetadata> {
    let built_in: HashMap<_, _> = app
        .models
        .iter()
        .map(|row| (row.model_ref.as_str(), row))
        .collect();
    let mut seen = HashSet::new();
    let mut placed = HashSet::new();
    let mut models = Vec::new();
    for row in rows {
        let Some(model_ref) = row["model_ref"].as_str() else {
            continue;
        };
        let original = built_in.get(model_ref).copied();
        let first = seen.insert(model_ref);
        if placed.contains(model_ref) {
            continue;
        }
        let compatible = row.get("requires").is_none_or(|requires| {
            requires.as_i64().is_some_and(|level| level < 0)
                || requires.as_u64().is_some_and(|level| level <= LEVEL)
        });
        let model = if first && compatible {
            ModelProviderMetadata::deserialize(row)
                .ok()
                .filter(|model| {
                    app.providers
                        .iter()
                        .any(|entry| entry.provider_id == model.provider_id)
                        && model.model_ref == format!("{}/{}", model.provider_id, model.model_id)
                        && model
                            .image_output
                            .as_ref()
                            .is_none_or(|output| output.validate().is_ok())
                })
        } else {
            None
        };
        if let Some(mut model) = model {
            model.api_base_url = original.and_then(|row| row.api_base_url.clone());
            model.server_url = original.and_then(|row| row.server_url.clone());
            model.image_tool_server_id = original.and_then(|row| row.image_tool_server_id.clone());
            model.image_tool_name = original.and_then(|row| row.image_tool_name.clone());
            model.extensions.remove("external_cli");
            if let Some(value) = original.and_then(|row| row.extensions.get("external_cli")) {
                model
                    .extensions
                    .insert("external_cli".into(), value.clone());
            }
            model.extensions.remove("requires");
            models.push(model);
            placed.insert(model_ref);
        } else if let Some(original) = original {
            models.push(original.clone());
            placed.insert(model_ref);
        }
    }
    models.extend(
        app.models
            .iter()
            .filter(|row| !placed.contains(row.model_ref.as_str()))
            .cloned(),
    );
    models
}
