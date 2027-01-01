use butler_runtime::almanac::{self, PlaceLabel};
use serde_json::{Map, Value, json};

use super::super::{AppApplication, app_error};
use super::{update::invalid_settings, validation::valid_time_of_day};
use crate::gateway::GatewayApplicationError;

pub(super) const KEYS: &[&str] = &["briefing_enabled", "briefing_times", "briefing_place"];

pub(super) fn valid(input: &Value) -> bool {
    input.get("briefing_enabled").is_none_or(Value::is_boolean)
        && input
            .get("briefing_place")
            .is_none_or(|v| v.is_null() || v.is_string())
        && input.get("briefing_times").is_none_or(|v| {
            v.as_array().is_some_and(|times| {
                (1..=10).contains(&times.len())
                    && times.iter().enumerate().all(|(index, time)| {
                        time.as_str().is_some_and(valid_time_of_day)
                            && !times[..index].contains(time)
                    })
            })
        })
}

pub(super) async fn sanitize(
    input: &Value,
    patch: &mut Value,
) -> Result<(), GatewayApplicationError> {
    if let Some(value) = input.get("briefing_enabled") {
        patch["briefing_enabled"] = value.clone();
    }
    if let Some(times) = input.get("briefing_times").and_then(Value::as_array) {
        let mut times = times.iter().filter_map(Value::as_str).collect::<Vec<_>>();
        times.sort_unstable();
        patch["briefing_times"] = json!(times);
    }
    if let Some(value) = input.get("briefing_place") {
        patch["briefing_place"] = if let Some(id) = value.as_str() {
            let id = id.to_owned();
            let place = tokio::task::spawn_blocking(move || almanac::find(&id))
                .await
                .map_err(GatewayApplicationError::internal_from)?
                .map_err(GatewayApplicationError::internal_from)?
                .ok_or_else(invalid_settings)?;
            json!({
                "id": place.id,
                "country": place.country,
                "en": label(&place.en),
                "ko": label(&place.ko),
            })
        } else {
            Value::Null
        };
    }
    Ok(())
}

pub(super) fn view(native: Option<&Value>, patch: &Value, output: &mut Map<String, Value>) {
    let native = native.unwrap_or(&Value::Null);
    let value = |key, field| patch.get(key).unwrap_or_else(|| &native[field]);
    let enabled = value("briefing_enabled", "enabled")
        .as_bool()
        .unwrap_or(true);
    let times = value("briefing_times", "times")
        .as_array()
        .map_or_else(|| json!(["08:00"]), |times| json!(times));
    let place = value("briefing_place", "place");
    let language = output
        .get("language")
        .and_then(Value::as_str)
        .unwrap_or("en");
    let place = place[language].as_object().map(|label| {
        let mut label = label.clone();
        label.insert("id".into(), place["id"].clone());
        label
    });
    output.insert("briefing_enabled".into(), json!(enabled));
    output.insert("briefing_times".into(), times);
    output.insert("briefing_place".into(), json!(place));
}

pub(super) fn remove_from_persistence(output: &mut Map<String, Value>) {
    for key in KEYS {
        output.remove(*key);
    }
}

fn label(place: &PlaceLabel) -> Value {
    json!({ "name": place.name, "region": place.region, "country": place.country })
}

impl AppApplication {
    pub(in crate::gateway::application) async fn search_places_owned(
        &self,
        query: String,
    ) -> Result<Value, GatewayApplicationError> {
        self.places_owned(move || almanac::search(&query, 8)).await
    }

    pub(in crate::gateway::application) async fn places_for_zone_owned(
        &self,
        zone: String,
    ) -> Result<Value, GatewayApplicationError> {
        self.places_owned(move || Ok(almanac::for_zone(&zone)?.into_iter().collect()))
            .await
    }

    /// Runs a place lookup off the async workers and labels it in the UI language.
    async fn places_owned(
        &self,
        lookup: impl FnOnce() -> std::io::Result<Vec<almanac::Place>> + Send + 'static,
    ) -> Result<Value, GatewayApplicationError> {
        let facts = self.dependencies.settings_facts.snapshot()?;
        let language = self
            .storage
            .read(move |db| super::ui_language(db, &facts))
            .await
            .map_err(app_error)?;
        let places = tokio::task::spawn_blocking(lookup)
            .await
            .map_err(GatewayApplicationError::internal_from)?
            .map_err(GatewayApplicationError::internal_from)?;
        let places = places
            .into_iter()
            .map(|place| {
                let localized = if language.as_str() == "ko" {
                    place.ko
                } else {
                    place.en
                };
                let mut output = label(&localized);
                output["id"] = json!(place.id);
                output
            })
            .collect::<Vec<_>>();
        Ok(json!({ "places": places }))
    }
}
