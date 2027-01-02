use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use super::{
    AppSettingsFacts, SETTINGS_KEY, events, model, onboarding, read_json, validation, wallpapers,
    write_json,
};
use crate::gateway::GatewayApplicationError;
use butler_core::public_text::trim_js_whitespace;

mod patch;

pub(super) const DEFAULT_PROJECT_WORKSPACE_SETTING_KEY: &str = "default-project-workspace-root";

pub(super) struct PreparedSettingsUpdate {
    pub patch: Value,
    pub projection: Value,
    pub workspace_root: Option<PathBuf>,
}

pub(super) async fn prepare(
    input: &Value,
    current: &Value,
    facts: &AppSettingsFacts,
    current_workspace_root: &Path,
    workspace_root: Option<PathBuf>,
) -> Result<PreparedSettingsUpdate, GatewayApplicationError> {
    if !validation::is_request(input) {
        return Err(invalid_settings());
    }
    super::proactive::validate_window(input, current)?;
    let mut patch = patch::sanitize(input, facts).await?;
    onboarding::merge_into_patch(&mut patch, input, current)?;
    let projection = project_after_refresh(
        current,
        &patch,
        facts,
        workspace_root.as_deref().unwrap_or(current_workspace_root),
    );
    Ok(PreparedSettingsUpdate {
        patch,
        projection,
        workspace_root,
    })
}

pub(super) fn project_after_refresh(
    current: &Value,
    patch: &Value,
    facts: &AppSettingsFacts,
    workspace_root: &std::path::Path,
) -> Value {
    let mut projection = patch::project(current, patch, facts, workspace_root);
    onboarding::project(&mut projection, patch);
    projection
}

impl super::super::AppApplication {
    pub(super) async fn persist_settings_update(
        &self,
        (mut stored_projection, schedule_mode_chosen): (Value, bool),
        event_payload: serde_json::Map<String, Value>,
        wallpaper_event: Option<serde_json::Map<String, Value>>,
        root: Option<std::path::PathBuf>,
    ) -> Result<(), crate::gateway::GatewayApplicationError> {
        let now = self.dependencies.identity_clock.now_iso();
        let subscribers = self.subscribers.clone();
        let github_off = stored_projection["github_status_enabled"] != true;
        self.storage
            .execute(move |db| {
                // The view resolves the schedule default (D7); store it only once
                // the user chose one, so an unsaved default keeps following the
                // conversation default.
                let saved = read_json(db, SETTINGS_KEY)?
                    .is_some_and(|stored| stored.get("schedule_access_mode").is_some());
                if !schedule_mode_chosen
                    && !saved
                    && let Some(fields) = stored_projection.as_object_mut()
                {
                    fields.remove("schedule_access_mode");
                }
                write_json(db, SETTINGS_KEY, &stored_projection, &now)?;
                events::append(
                    db,
                    &subscribers,
                    "settings.updated",
                    None,
                    event_payload,
                    &now,
                )?;
                if let Some(payload) = wallpaper_event {
                    events::append(db, &subscribers, wallpapers::CHANGED, None, payload, &now)?;
                }
                if let Some(persisted_root) = root {
                    write_json(
                        db,
                        DEFAULT_PROJECT_WORKSPACE_SETTING_KEY,
                        &json!(persisted_root.to_string_lossy()),
                        &now,
                    )?;
                }
                Ok(())
            })
            .await
            .map_err(super::super::app_error)?;
        if github_off {
            super::super::canon::git_hosting::stop(self);
        }
        Ok(())
    }

    pub(super) async fn save_briefing_settings(
        &self,
        current: &Value,
        projection: &Value,
        patch: &Value,
    ) -> Result<(), GatewayApplicationError> {
        let enabled = (current["briefing_enabled"] != projection["briefing_enabled"])
            .then(|| projection["briefing_enabled"].as_bool())
            .flatten();
        let times = current["briefing_times"] != projection["briefing_times"];
        let wake = [
            "briefing_enabled",
            "briefing_times",
            "briefing_place",
            "timezone",
            "quiet_hours_start",
            "quiet_hours_end",
        ]
        .iter()
        .any(|key| patch.get(key).is_some());
        if enabled.is_some() || times {
            let now = self.dependencies.identity_clock.now_iso();
            self.storage
                .execute(move |db| {
                    super::super::initiated::briefing::settings_changed(db, &now, enabled, times)
                })
                .await
                .map_err(super::super::app_error)?;
        }
        if wake {
            self.automation_wake.notify_one();
        }
        Ok(())
    }
}

pub(super) fn invalid_settings() -> GatewayApplicationError {
    GatewayApplicationError::Public {
        status: 400,
        code: "invalid_settings_request".into(),
        message: "Settings update contains unsupported fields.".into(),
        source: None,
    }
}

/// A settings patch named a model (`field`) that is unknown, not runtime
/// supported, or explicitly disabled.
pub(super) fn model_unavailable(field: &str) -> GatewayApplicationError {
    GatewayApplicationError::Public {
        status: 400,
        code: "settings_model_unavailable".into(),
        message: format!("The selected {field} is not an available model."),
        source: None,
    }
}

pub(super) fn persistence_projection(projection: &Value) -> Value {
    let mut value = projection.as_object().cloned().unwrap_or_default();
    super::briefing::remove_from_persistence(&mut value);
    value.remove("model_fallback");
    value.remove("command_sandbox_available");
    Value::Object(value)
}

pub(super) fn event_payload(projection: &Value) -> Map<String, Value> {
    let enabled = projection
        .get("worker_profiles")
        .and_then(Value::as_array)
        .map(|profiles| {
            profiles
                .iter()
                .filter(|profile| profile.get("enabled").and_then(Value::as_bool) == Some(true))
                .count()
        })
        .unwrap_or(0);
    let fields = [
        "diagnostics_enabled",
        "log_level",
        "log_category_levels",
        "bridge_mode",
        "language",
        "model",
        "reasoning_effort",
        "timezone",
        "recall_mode",
        "recall_judge_model",
        "consolidation_model",
        "consolidation_time",
        "proactive_level",
        "proactive_research_enabled",
        "proactive_research_browser",
        "quiet_hours_start",
        "quiet_hours_end",
        "briefing_enabled",
        "briefing_times",
        "briefing_place",
        "consolidation_reasoning_effort",
        "effective_consolidation_model",
        "context_window_tokens",
        "max_simultaneous_workers",
        "access_mode",
        "command_sandbox_enabled",
        "appearance_theme",
        "text_size",
        "collapse_message_box",
        "show_thinking",
        "reduce_motion",
        "github_status_enabled",
        "main_screen_theme",
        "main_screen_theme_preset",
        "main_screen_theme_custom_colors",
        "wallpaper",
        "composer_decoration",
        "conversation_background",
        "translucent_sidebar",
        "smart_grouping_enabled",
        "desktop_notifications",
        "desktop_tray_enabled",
        "web_search",
        "browser",
        "model_fallback",
        "default_project_workspace_label",
        onboarding::KEY,
    ];
    let mut settings = Map::new();
    for field in fields {
        if let Some(value) = projection.get(field) {
            settings.insert(field.into(), value.clone());
        }
    }
    settings.insert("enabled_worker_profile_count".into(), json!(enabled));
    let mut payload = Map::new();
    payload.insert("settings".into(), Value::Object(settings));
    payload
}

fn reasonings_for<'a>(
    model_ref: &str,
    facts: &'a AppSettingsFacts,
) -> (
    &'a [butler_turn::btcc::ReasoningEffort],
    butler_turn::btcc::ReasoningEffort,
) {
    let found = facts
        .known_models
        .iter()
        .chain(facts.registered_models.iter())
        .find(|value| value.model_ref == model_ref);
    found.map_or((&[], butler_turn::btcc::ReasoningEffort::Medium), |value| {
        (
            &value.reasoning_efforts,
            value.default_reasoning_effort.clone(),
        )
    })
}

fn normalized_known_model(value: &str, facts: &AppSettingsFacts) -> Option<String> {
    let trimmed = trim_js_whitespace(value);
    let found = model::find_unique(trimmed, &facts.known_models)
        .or_else(|| model::find_unique(trimmed, &facts.registered_models))?;
    (found.runtime_supported && found.enabled).then(|| found.model_ref.clone())
}

pub(super) fn available_model_ref(value: &str, facts: &AppSettingsFacts) -> Option<String> {
    normalized_known_model(value, facts)
}

pub(super) fn normalize_model_fallback(
    input: &Value,
    current: &Value,
    primary: &str,
    facts: &AppSettingsFacts,
) -> Value {
    let input = input.as_object();
    let current = current.as_object();
    let enabled = input
        .and_then(|value| value.get("enabled"))
        .and_then(Value::as_bool)
        .or_else(|| {
            current
                .and_then(|value| value.get("enabled"))
                .and_then(Value::as_bool)
        })
        == Some(true);
    let mut models = Vec::new();
    let mut identities = Vec::<String>::new();
    let add_identity = |model: &crate::gateway::AppModelMetadata| {
        format!(
            "{}:{}",
            model
                .provider_family_id
                .as_deref()
                .unwrap_or(&model.provider_id),
            model.model_id
        )
    };
    if let Some(primary) = facts
        .known_models
        .iter()
        .chain(facts.registered_models.iter())
        .find(|value| value.model_ref == primary)
    {
        identities.push(add_identity(primary));
    }
    let requested = input
        .and_then(|value| value.get("models"))
        .and_then(Value::as_array)
        .or_else(|| {
            current
                .and_then(|value| value.get("models"))
                .and_then(Value::as_array)
        });
    if let Some(requested) = requested {
        for value in requested.iter().filter_map(Value::as_str) {
            let Some(model) = model::find_unique(value, &facts.registered_models) else {
                continue;
            };
            if !model.runtime_supported || !model.registered || !model.enabled {
                continue;
            }
            let identity = add_identity(model);
            if identities.contains(&identity) {
                continue;
            }
            identities.push(identity);
            models.push(model.model_ref.clone());
            if models.len() == 5 {
                break;
            }
        }
    }
    json!({"enabled":enabled,"models":models})
}

/// Repeated surface preferences have no mutation or persistence work.
pub(super) fn unchanged_preferences(patch: &Value, current: &Value) -> bool {
    unchanged_composer_fold(patch, current)
        || super::composer_decoration::unchanged(patch, current)
        || super::conversation_background::unchanged(patch, current)
}

fn unchanged_composer_fold(patch: &Value, current: &Value) -> bool {
    patch.as_object().is_some_and(|patch| {
        patch.len() == 1
            && patch
                .get("collapse_message_box")
                .is_some_and(|value| Some(value) == current.get("collapse_message_box"))
    })
}
