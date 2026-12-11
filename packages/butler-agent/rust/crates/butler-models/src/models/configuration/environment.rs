use std::{collections::HashMap, path::PathBuf};

use serde_json::Value;

use super::{ModelConfiguration, ModelConfigurationEnvironment};

pub(super) fn openai_api_key(environment: &ModelConfigurationEnvironment) -> Option<&str> {
    if super::sealed::is_enabled() {
        return None;
    }
    environment
        .openai_api_key
        .as_deref()
        .map(butler_core::public_text::trim_js_whitespace)
        .filter(|key| !key.is_empty())
}

impl ModelConfiguration {
    /// Marks top-level OpenAI hosted models ready when runtime auth can use
    /// a key from the process or private environment outside sealed mode.
    pub async fn apply_environment_availability(&self, value: &mut Value) {
        let path = self
            .data_root
            .join(butler_platform::data_paths::ENVIRONMENT);
        let private = tokio::task::spawn_blocking(move || {
            butler_core::configuration::read_private_environment(&path).unwrap_or_default()
        })
        .await
        .unwrap_or_default();
        let mut environment = self.environment.clone();
        merge_private_auth_environment(&mut environment, &private);
        if openai_api_key(&environment).is_some()
            && let Some(models) = value.get_mut("models").and_then(Value::as_array_mut)
        {
            for model in models {
                if model["provider_id"] == "openai" && model["external_cli"].as_bool() != Some(true)
                {
                    model["availability"] = "ready".into();
                }
            }
        }
    }
}

pub(super) fn merge_private_auth_environment(
    target: &mut ModelConfigurationEnvironment,
    private: &HashMap<String, String>,
) {
    fn string(target: &mut Option<String>, private: &HashMap<String, String>, key: &str) {
        if target.as_deref().is_none_or(str::is_empty) {
            *target = private.get(key).cloned().filter(|value| !value.is_empty());
        }
    }
    fn path(target: &mut Option<PathBuf>, private: &HashMap<String, String>, key: &str) {
        if target
            .as_ref()
            .is_none_or(|value| value.as_os_str().is_empty())
        {
            *target = private
                .get(key)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from);
        }
    }

    string(&mut target.openai_api_key, private, "OPENAI_API_KEY");
    path(
        &mut target.chatgpt_auth_dir,
        private,
        "BUTLER_CHATGPT_AUTH_DIR",
    );
}
