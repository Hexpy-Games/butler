//! Config-backed briefing preferences.
use super::{ModelConfiguration, SettingsError};
use butler_core::configuration;
use serde_json::{Map, Value};
use std::path::Path;

impl ModelConfiguration {
    pub async fn set_briefing_settings(
        &self,
        patch: &Map<String, Value>,
        root: &Path,
    ) -> Result<(), SettingsError> {
        let values = [
            ("briefing_enabled", "enabled"),
            ("briefing_times", "times"),
            ("briefing_place", "place"),
        ]
        .into_iter()
        .filter_map(|(key, field)| Some((field.to_owned(), patch.get(key)?.clone())))
        .collect::<Vec<_>>();
        let guard = self.configuration_writes.acquire_owned().await;
        let path = root.join("butler.config.json");
        tokio::task::spawn_blocking(move || {
            let _guard = guard;
            let _change = configuration::lock_file(&path)?;
            let mut config = configuration::read_json_object(&path)?;
            let object = butler_core::json::object_mut(&mut config);
            butler_core::json::object_field_mut(object, "briefing").extend(values);
            configuration::write_json_atomic(&path, &config)?;
            Ok(())
        })
        .await
        .map_err(SettingsError::WriteTask)?
    }
}
