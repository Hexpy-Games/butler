//! The user profile: candidate facts extracted from conversations, their
//! review state, and the profile section projected into prompts.

mod candidates;
mod contracts;
mod coverage_health;
mod error;
mod extraction;
mod extractor_config;
mod migration_prompt;
mod naming;
mod onboarding;
mod presets;
mod projection;
mod service;
mod storage;
mod understanding;

pub use contracts::{
    CanonicalProfileMessage, CanonicalProfilePart, CanonicalProfileScalar, CanonicalProfileScan,
    CanonicalProfileSourceFactory, CanonicalProfileSourceReader, ClearProfilingResult,
    FirstChatOnboardingUpdate, PersonalizationProfile, PersonalizationProfileUpdate, ProfileError,
    ProfileHostFacts, ProfileModelTranscriptCaptureOptions, ProfileResult,
    ProfileThirdPartyImportOptions, ProfilingConsentSnapshot, ProfilingExtractorModelSnapshot,
    ProfilingMode, RuntimeProfileProjection,
};
pub use coverage_health::ProfileCoverageHealth;
pub use error::ProfileCode;
pub(crate) use extractor_config::read as read_profiling_extractor_model;
pub use migration_prompt::third_party_migration_prompt;
pub use presets::{PersonaLocale, PersonaPreset, PersonaPresetMatch, PersonaPresets};
pub use service::ProfileService;

/// Whether first-chat onboarding is complete.
pub fn first_chat_onboarding_complete(data_root: &std::path::Path, now: &str) -> bool {
    onboarding::read(data_root, now).status == "complete"
}

/// What to call the user in `language`: the form they set, else one made from
/// their name.
pub fn principal_address(data_root: &std::path::Path, language: &str) -> Option<String> {
    let profile = naming::read(data_root);
    if profile.preferred_address.is_empty() {
        naming::default_address(&profile.principal_name, language)
    } else {
        Some(profile.preferred_address)
    }
}

/// The id and text of the active persona, when one is set.
pub fn active_briefing_persona(data_root: &std::path::Path) -> (Option<String>, Option<String>) {
    let text = std::fs::read_to_string(data_root.join("personas/active.md"))
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty());
    let id = text.as_ref().map(|_| "active".to_owned());
    (id, text)
}

mod admission;
pub use admission::{admitted_profile_message_ids, profile_message_is_admitted};
