//! Catalog values used by the E2E harness.
#![allow(clippy::expect_used, clippy::panic, reason = "fixture assertions")]

use serde_json::Value;

const CATALOG: &str = include_str!("../../../butler-models/src/models/catalog/static-catalog.json");

pub fn routine_model(provider: &str) -> String {
    let catalog: Value = serde_json::from_str(CATALOG).expect("invalid static model catalog JSON");
    catalog["providers"]
        .as_array()
        .expect("static model catalog is missing providers")
        .iter()
        .find(|row| row["provider_id"] == provider)
        .and_then(|row| row["presets"]["routine"]["model"].as_str())
        .unwrap_or_else(|| panic!("static model catalog is missing a routine model for {provider}"))
        .to_owned()
}

pub fn image_model_count() -> usize {
    let catalog: Value = serde_json::from_str(CATALOG).expect("invalid static model catalog JSON");
    catalog["models"]
        .as_array()
        .expect("static model catalog is missing models")
        .iter()
        .filter(|row| row["image_output"].is_object())
        .count()
}
