//! Onboarding state the App keeps in the agent (#230), settings field
//! `onboarding: {consent_version, accepted_at, completed_at}`.
//!
//! The App owns the meaning: it skips first-run setup once `completed_at`
//! is set, and a newer `consent_version` than the accepted one shows the
//! consent step again. The agent stores and validates the values.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

/// Settings key of the onboarding state.
pub(super) const KEY: &str = "onboarding";

/// Longest accepted timestamp text.
const MAX_TIMESTAMP_CHARS: usize = 64;

/// The stored onboarding state; every field may be null.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct Onboarding {
    pub(super) consent_version: Option<u32>,
    pub(super) accepted_at: Option<String>,
    pub(super) completed_at: Option<String>,
}

/// A PATCH of the onboarding state: a field that is present replaces the
/// stored one (`null` clears it); an absent field keeps it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OnboardingPatch {
    #[serde(default, deserialize_with = "present")]
    consent_version: Option<Option<u32>>,
    #[serde(default, deserialize_with = "present")]
    accepted_at: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    completed_at: Option<Option<String>>,
}

/// Marks a field that is present in the input, including an explicit null.
fn present<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

impl OnboardingPatch {
    fn parse(value: &Value) -> Option<Self> {
        let patch = Self::deserialize(value).ok()?;
        let valid = [&patch.accepted_at, &patch.completed_at]
            .into_iter()
            .flatten()
            .flatten()
            .all(|value| is_timestamp(value));
        valid.then_some(patch)
    }

    fn apply(self, mut onboarding: Onboarding) -> Onboarding {
        if let Some(value) = self.consent_version {
            onboarding.consent_version = value;
        }
        if let Some(value) = self.accepted_at {
            onboarding.accepted_at = value;
        }
        if let Some(value) = self.completed_at {
            onboarding.completed_at = value;
        }
        onboarding
    }
}

/// RFC 3339 date-time text, as the App writes `Date.prototype.toISOString`.
fn is_timestamp(value: &str) -> bool {
    value.chars().count() <= MAX_TIMESTAMP_CHARS
        && chrono::DateTime::parse_from_rfc3339(value).is_ok()
}

/// Whether `value` is an acceptable `onboarding` PATCH value.
pub(super) fn is_patch(value: &Value) -> bool {
    OnboardingPatch::parse(value).is_some()
}

/// The onboarding state of a stored or projected settings object; a
/// missing or unreadable value reads as all null.
pub(super) fn view(settings: &Map<String, Value>) -> Value {
    let mut onboarding = settings
        .get(KEY)
        .and_then(|value| Onboarding::deserialize(value).ok())
        .unwrap_or_default();
    // Previously saved versions without an acceptance must require renewal.
    if missing_acceptance(&onboarding) {
        onboarding.consent_version = None;
    }
    serde_json::to_value(onboarding).unwrap_or(Value::Null)
}

fn missing_acceptance(onboarding: &Onboarding) -> bool {
    onboarding
        .consent_version
        .is_some_and(|version| version > 0)
        && onboarding
            .accepted_at
            .as_ref()
            .is_none_or(|at| !is_timestamp(at))
}

/// Adds the merged onboarding state to a sanitized settings `patch` when
/// the request `input` changes it. `current` is the settings view.
pub(super) fn merge_into_patch(
    patch: &mut Value,
    input: &Value,
    current: &Value,
) -> Result<(), crate::gateway::GatewayApplicationError> {
    let (Some(requested), Some(patch)) = (
        input.get(KEY).and_then(OnboardingPatch::parse),
        patch.as_object_mut(),
    ) else {
        return Ok(());
    };
    let stored = current
        .get(KEY)
        .and_then(|value| Onboarding::deserialize(value).ok())
        .unwrap_or_default();
    let merged = requested.apply(stored);
    if missing_acceptance(&merged) {
        return Err(super::update::invalid_settings());
    }
    if let Ok(merged) = serde_json::to_value(merged) {
        patch.insert(KEY.into(), merged);
    }
    Ok(())
}

/// Copies the patch's onboarding state into the settings `projection`.
pub(super) fn project(projection: &mut Value, patch: &Value) {
    if let (Some(value), Some(projection)) = (patch.get(KEY), projection.as_object_mut()) {
        projection.insert(KEY.into(), value.clone());
    }
}

/// Whether the stored settings record onboarding acceptance or completion.
pub fn onboarding_recorded(db: &rusqlite::Connection) -> std::io::Result<bool> {
    let settings = super::persistence::read_json(db, super::SETTINGS_KEY)
        .map_err(std::io::Error::other)?
        .unwrap_or(Value::Null);
    Ok(!settings[KEY]["accepted_at"].is_null() || !settings[KEY]["completed_at"].is_null())
}

pub(super) fn may_accept(input: &Value, current: &Value) -> bool {
    input.get(KEY).is_some() && current[KEY]["accepted_at"].is_null()
}

impl super::super::AppApplication {
    pub(in crate::gateway::application) async fn update_settings_owned(
        &self,
        input: Value,
    ) -> Result<Value, crate::gateway::GatewayApplicationError> {
        let (_, (projection, may_accept)) = self
            .update_settings_from(input, super::WallpaperOrigin::User)
            .await?;
        self.turn_on_vault_after_consent(may_accept, &projection)
            .await?;
        super::logging::apply(&projection).await?;
        Ok(projection)
    }

    async fn turn_on_vault_after_consent(
        &self,
        may_accept: bool,
        projection: &Value,
    ) -> Result<(), crate::gateway::GatewayApplicationError> {
        if may_accept && !projection[KEY]["accepted_at"].is_null() {
            self.dependencies
                .setup
                .turn_on_butler_vault_after_consent()
                .await?;
        }
        Ok(())
    }
}
