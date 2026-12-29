use std::collections::{HashMap, HashSet};

use chrono::DateTime;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{ModelCatalogError, ModelProviderMetadata, ReasoningEffort, StaticCatalog};
use super::{WorkerModelPreset, presets::StaticProviderEntry, registered::safe_label};

const FORMAT: u64 = 1;
/// What this build can run. A row whose `requires` is higher needs a newer Butler.
const LEVEL: u64 = 1;

/// Everything else on a row decides where requests go or which program runs, and stays built-in.
const DOWNLOADABLE: &[&str] = &[
    "model_id",
    "model_ref",
    "aliases",
    "display_name",
    "status",
    "context_window_tokens",
    "max_output_tokens",
    "default_reasoning_effort",
    "reasoning_efforts",
    "reasoning_budget_tokens",
    "token_estimator",
    "source_url",
    "runtime_supported",
    "hosted_api_shape",
    "reasoning_wire",
    "explicit_prompt_cache",
    "tier",
    "pricing",
    "output_modalities",
    "image_output",
    "image_input_support",
    "image_input_modalities",
    "image_accepted_mime_types",
    "image_max_inline_bytes",
    "image_max_width",
    "image_max_height",
    "image_max_pixels",
    "image_max_patches",
    "image_limit_sources",
    "image_capability_source",
    "image_capability_source_url",
    "image_capability_verified_at",
    "image_capability_revision",
    "image_capability_digest",
    "image_endpoint_profile_id",
    "image_carrier_protocol",
    "image_route_health",
];

/// Accept a different publication newer than the app, even if the current one is dated later.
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
    let app_date = DateTime::parse_from_rfc3339(&app.updated_at)
        .map_err(|_| ModelCatalogError::rejected("Invalid built-in catalog date."))?;
    if date <= app_date || date == current_date {
        return Ok(None);
    }

    let mut models = combine_models(app, rows(&file, "models"));
    let (providers, presets) = loop {
        let (providers, presets, restore) = combine_presets(app, &file, &models);
        let mut restored = false;
        for (row, downloaded) in &mut models {
            if *downloaded
                && restore.contains(row.model_ref.as_str())
                && let Some(original) = app
                    .models
                    .iter()
                    .find(|original| original.model_ref == row.model_ref)
            {
                *row = original.clone();
                *downloaded = false;
                restored = true;
            }
        }
        if !restored {
            break (providers, presets);
        }
    };

    let mut claimed = HashMap::<String, HashSet<String>>::new();
    for (row, _) in models.iter().filter(|(_, downloaded)| *downloaded) {
        let names = claimed.entry(row.provider_id.clone()).or_default();
        names.insert(row.model_id.clone());
        names.extend(row.aliases.iter().flatten().cloned());
    }
    for (row, _) in models.iter_mut().filter(|(_, downloaded)| !*downloaded) {
        if let (Some(aliases), Some(names)) = (&mut row.aliases, claimed.get(&row.provider_id)) {
            aliases.retain(|alias| !names.contains(alias));
        }
    }

    StaticCatalog {
        updated_at: updated_at.to_owned(),
        models: models.into_iter().map(|(row, _)| row).collect(),
        providers,
        presets,
    }
    .checked()
    .map(Some)
}

fn rows<'a>(file: &'a Map<String, Value>, key: &str) -> impl Iterator<Item = &'a Value> {
    file.get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn combine_presets(
    app: &StaticCatalog,
    file: &Map<String, Value>,
    models: &[(ModelProviderMetadata, bool)],
) -> (
    Vec<StaticProviderEntry>,
    Vec<WorkerModelPreset>,
    HashSet<String>,
) {
    let models_by_ref: HashMap<_, _> = models
        .iter()
        .map(|(row, _)| (row.model_ref.as_str(), row))
        .collect();
    let mut restore = HashSet::new();
    let mut check = |provider: &str, model: &str, effort: ReasoningEffort, fallback| {
        let valid = models_by_ref.get(model).is_some_and(|row| {
            row.provider_id == provider
                && row.runtime_supported
                && !row.is_image_output()
                && row.supports_preset_effort(effort)
        });
        if fallback && !valid {
            restore.insert(model.to_owned());
        }
        valid || fallback
    };
    let providers = app
        .providers
        .iter()
        .map(|built_in| {
            let mut valid = |entry: &StaticProviderEntry, fallback| {
                let presets = &entry.presets;
                std::iter::once(&presets.routine)
                    .chain(presets.planning.as_ref())
                    .chain(presets.browsing.as_ref())
                    .all(|preset| check(&entry.provider_id, &preset.model, preset.effort, fallback))
            };
            rows(file, "providers")
                .find(|row| row["provider_id"].as_str() == Some(&built_in.provider_id))
                .and_then(|row| StaticProviderEntry::deserialize(row).ok())
                .filter(|entry| valid(entry, false))
                .map(|entry| StaticProviderEntry {
                    presets: entry.presets,
                    ..built_in.clone()
                })
                .unwrap_or_else(|| {
                    valid(built_in, true);
                    built_in.clone()
                })
        })
        .collect();
    let presets = app
        .presets
        .iter()
        .map(|built_in| {
            let provider = &built_in.provider_id;
            let mut valid = |entry: &WorkerModelPreset, fallback| {
                [&entry.deep_work, &entry.routine_work]
                    .into_iter()
                    .all(|rule| check(provider, &rule.model, rule.reasoning_effort, fallback))
            };
            let mut merged = built_in.clone();
            if let Some(entry) = rows(file, "presets")
                .find(|row| row["provider_id"].as_str() == Some(provider))
                .and_then(|row| WorkerModelPreset::deserialize(row).ok())
                .filter(|entry| valid(entry, false))
            {
                merged.deep_work.model = entry.deep_work.model;
                merged.deep_work.reasoning_effort = entry.deep_work.reasoning_effort;
                merged.routine_work.model = entry.routine_work.model;
                merged.routine_work.reasoning_effort = entry.routine_work.reasoning_effort;
            } else {
                valid(built_in, true);
            }
            merged
        })
        .collect();

    (providers, presets, restore)
}

fn combine_models<'a>(
    app: &StaticCatalog,
    rows: impl Iterator<Item = &'a Value>,
) -> Vec<(ModelProviderMetadata, bool)> {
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
            merge_model(app, row, original)
        } else {
            None
        };
        if let Some(model) = model {
            models.push((model, true));
            placed.insert(model_ref);
        } else if let Some(original) = original {
            models.push((original.clone(), false));
            placed.insert(model_ref);
        }
    }
    models.extend(
        app.models
            .iter()
            .filter(|row| !placed.contains(row.model_ref.as_str()))
            .map(|row| (row.clone(), false)),
    );
    models
}

fn merge_model(
    app: &StaticCatalog,
    row: &Value,
    original: Option<&ModelProviderMetadata>,
) -> Option<ModelProviderMetadata> {
    let provider = row["provider_id"].as_str()?;
    if !app
        .providers
        .iter()
        .any(|entry| entry.provider_id == provider)
        || original.is_some_and(|row| row.provider_id != provider)
    {
        return None;
    }
    let merged = match original {
        Some(original) => serde_json::to_value(original).ok()?,
        None => {
            let provider_rows = || app.models.iter().filter(|row| row.provider_id == provider);
            let first = provider_rows()
                .find(|row| !row.is_image_output())
                .or_else(|| provider_rows().next())?;
            json!({
                "provider_id": provider,
                "provider_label": first.provider_label,
                "provider_family_id": first.provider_family_id,
            })
        }
    };
    let Value::Object(mut merged) = merged else {
        return None;
    };
    for &key in DOWNLOADABLE {
        merged.remove(key);
        if let Some(value) = row.get(key) {
            merged.insert(key.into(), value.clone());
        }
    }
    let model_id = merged.get("model_id")?.as_str()?;
    let label = safe_label(merged.get("display_name"), model_id);
    merged.insert("display_name".into(), label.into());
    let model = serde_json::from_value::<ModelProviderMetadata>(Value::Object(merged)).ok()?;
    (model.model_ref == format!("{provider}/{}", model.model_id)
        && valid_name(&model.model_id)
        && model.aliases.iter().flatten().all(|alias| {
            valid_name(alias)
                && !app.models.iter().any(|row| {
                    row.provider_id != provider
                        && (&row.model_ref == alias
                            || row.aliases.iter().flatten().any(|name| name == alias))
                })
        })
        && model.image_output.as_ref().is_none_or(|output| {
            // The endpoint decides which company receives the provider key.
            output.validate().is_ok()
                && output
                    .sizes
                    .iter()
                    .chain(&output.qualities)
                    .chain(&output.extra_qualities)
                    .chain(&output.default_quality)
                    .all(|name| valid_name(name))
                && app.models.iter().any(|row| {
                    row.provider_id == provider
                        && row
                            .image_output
                            .as_ref()
                            .is_some_and(|built_in| built_in.endpoint == output.endpoint)
                })
        }))
    .then_some(model)
}

fn valid_name(name: &str) -> bool {
    (1..=128).contains(&name.len())
        && name
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || b"._:/@+-".contains(&ch))
}
