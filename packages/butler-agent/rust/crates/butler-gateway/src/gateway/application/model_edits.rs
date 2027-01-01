use serde_json::{Map, Value, json};
use tokio_util::sync::CancellationToken;

use super::AppModelCatalogCommand;
use crate::gateway::application::{
    AppApplication, AppStorageError, GatewayApplicationError, app_error, automations::model_edit,
    settings, wallpapers::WallpaperOrigin,
};

impl AppApplication {
    pub(in crate::gateway::application) async fn model_catalog_owned(
        &self,
        command: AppModelCatalogCommand,
        cancellation: CancellationToken,
    ) -> Result<Value, GatewayApplicationError> {
        let catalog = &self.dependencies.model_catalog;
        if !matches!(
            command,
            AppModelCatalogCommand::UpdateHosted { .. }
                | AppModelCatalogCommand::UpdateLocal { .. }
        ) {
            return catalog.execute(command, cancellation).await;
        }

        let guard = self.settings_update_lock.lock().await;
        let settings = self.worker_profile_settings().await?;
        let mut result = catalog.execute(command, cancellation.clone()).await?;
        let from = result["previous_model_ref"]
            .as_str()
            .ok_or_else(GatewayApplicationError::internal)?;
        let to = result["model"]["model_ref"]
            .as_str()
            .ok_or_else(GatewayApplicationError::internal)?;
        if from == to {
            return Ok(result);
        }

        self.dependencies.settings_facts.refresh().await?;
        let facts = self.dependencies.settings_facts.snapshot()?;
        let subscribers = self.subscribers.clone();
        let now = self.dependencies.identity_clock.now_iso();
        let (old_ref, new_ref) = (from.to_owned(), to.to_owned());
        self.storage
            .execute(move |db| {
                let tx = db.savepoint().map_err(AppStorageError::sqlite)?;
                settings::replace_session_model(
                    &tx,
                    &subscribers,
                    &facts,
                    &old_ref,
                    &new_ref,
                    &now,
                )?;
                model_edit::replace_automation_model(&tx, &subscribers, &old_ref, &new_ref, &now)?;
                tx.commit().map_err(AppStorageError::sqlite)
            })
            .await
            .map_err(app_error)?;

        let patch = settings_patch(&settings, from, to);
        if !patch.is_empty() {
            self.update_settings_holding(guard, Value::Object(patch), WallpaperOrigin::User)
                .await?;
        }
        result["catalog"] = catalog
            .execute(AppModelCatalogCommand::Read, cancellation)
            .await?;
        Ok(result)
    }
}

fn settings_patch(settings: &Value, from: &str, to: &str) -> Map<String, Value> {
    let mut patch = Map::new();
    for key in ["model", "recall_judge_model", "consolidation_model"] {
        if settings[key] == from {
            patch.insert(key.into(), to.into());
        }
    }
    if settings["browser"]["browsing_agent"] == from {
        patch.insert("browser".into(), json!({"browsing_agent": to}));
    }
    if let Some(profiles) = settings["worker_profiles"].as_array()
        && profiles.iter().any(|profile| profile["model"] == from)
    {
        let mut profiles = profiles.clone();
        for profile in &mut profiles {
            if profile["model"] == from {
                profile["model"] = to.into();
            }
        }
        patch.insert("worker_profiles".into(), Value::Array(profiles));
    }
    let mut fallback = settings["model_fallback"].clone();
    if let Some(models) = fallback["models"].as_array_mut()
        && models.iter().any(|model| model == from)
    {
        for model in models {
            if model == from {
                *model = to.into();
            }
        }
        patch.insert("model_fallback".into(), fallback);
    }
    patch
}
