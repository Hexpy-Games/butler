//! The names Butler and the user go by, and private JSON writes.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use serde::Deserialize;
use serde_json::Value;

use super::contracts::{
    PersonalizationProfile, PersonalizationProfileUpdate, ProfileError, ProfileResult,
};
use crate::lenient;
use crate::profile::ProfileCode;

const TEXT_LIMIT: usize = 256;

/// The forms of address by language, shared with the app.
static ADDRESS_FORMS: LazyLock<HashMap<String, AddressForm>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../butler-i18n/src/address-forms.json"
    ))
    .unwrap_or_default()
});

#[derive(Deserialize)]
struct AddressForm {
    form: String,
    complete_endings: Vec<String>,
}

/// What Butler calls someone who gave a name and no form of address; an
/// unknown language reads as "en".
pub(super) fn default_address(name: &str, language: &str) -> Option<String> {
    let name = butler_core::public_text::trim_js_whitespace(name);
    if name.is_empty() {
        return None;
    }
    let forms = ADDRESS_FORMS
        .get(language)
        .or_else(|| ADDRESS_FORMS.get("en"))?;
    let complete = forms
        .complete_endings
        .iter()
        .any(|ending| name.ends_with(ending.as_str()));
    Some(if complete {
        name.to_owned()
    } else {
        forms.form.replace("{name}", name)
    })
}

pub(super) fn path(data_root: &Path) -> PathBuf {
    data_root.join("personalization/profile.json")
}

pub(super) fn read(data_root: &Path) -> PersonalizationProfile {
    let Ok(bytes) = fs::read(path(data_root)) else {
        return PersonalizationProfile::default();
    };
    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
        return PersonalizationProfile::default();
    };
    let stored: StoredProfile = lenient::view(&value);
    let field = |value: Option<String>| {
        value
            .map(|value| bounded(&value, TEXT_LIMIT))
            .unwrap_or_default()
    };
    PersonalizationProfile {
        butler_nickname: field(stored.butler_nickname),
        principal_name: field(stored.principal_name),
        preferred_address: field(stored.preferred_address),
        updated_at: stored.updated_at,
    }
}

/// `personalization/profile.json` as stored; a field with the wrong type
/// reads as absent.
#[derive(Default, Deserialize)]
#[serde(default)]
struct StoredProfile {
    #[serde(deserialize_with = "lenient::option")]
    butler_nickname: Option<String>,
    #[serde(deserialize_with = "lenient::option")]
    principal_name: Option<String>,
    #[serde(deserialize_with = "lenient::option")]
    preferred_address: Option<String>,
    #[serde(deserialize_with = "lenient::option")]
    updated_at: Option<String>,
}

pub(super) fn update(
    data_root: &Path,
    input: &PersonalizationProfileUpdate,
    now_iso: &str,
    pid: u32,
    now_ms: i64,
) -> ProfileResult<PersonalizationProfile> {
    let mut next = read(data_root);
    if let Some(value) = &input.butler_nickname {
        next.butler_nickname = bounded(value, TEXT_LIMIT);
    }
    if let Some(value) = &input.principal_name {
        next.principal_name = bounded(value, TEXT_LIMIT);
    }
    if let Some(value) = &input.preferred_address {
        next.preferred_address = bounded(value, TEXT_LIMIT);
    }
    next.updated_at = Some(now_iso.to_owned());
    atomic_json(&path(data_root), &next, pid, now_ms)?;
    Ok(next)
}

pub(super) fn render(profile: &PersonalizationProfile, language: &str) -> Option<String> {
    let mut rows = Vec::new();
    if !profile.butler_nickname.is_empty() {
        rows.push(format!("- Butler nickname: {}", profile.butler_nickname));
    }
    if !profile.principal_name.is_empty() {
        rows.push(format!("- Principal name: {}", profile.principal_name));
    }
    if !profile.preferred_address.is_empty() {
        rows.push(format!(
            "- Address the principal as: {}",
            profile.preferred_address
        ));
    } else if let Some(address) = default_address(&profile.principal_name, language) {
        rows.push(format!(
            "- Default form of address, unless a saved instruction or the persona sets or uses another: {address}"
        ));
    }
    (!rows.is_empty()).then(|| format!(
        "# Personalization Profile\n\n{}\n\nUse these naming preferences naturally. Do not force the address into every message.",
        rows.join("\n")
    ))
}

pub(super) fn bounded(value: &str, limit: usize) -> String {
    let normalized = value.replace("\r\n", "\n");
    let normalized = butler_core::public_text::trim_js_whitespace(&normalized);
    if normalized.encode_utf16().count() <= limit {
        return normalized.to_owned();
    }
    let mut units = 0;
    normalized
        .chars()
        .take_while(|character| {
            let next = units + character.len_utf16();
            if next > limit {
                false
            } else {
                units = next;
                true
            }
        })
        .collect()
}

pub(super) fn collapse_js_whitespace(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut pending_space = false;
    for character in value.chars() {
        if butler_core::public_text::is_js_whitespace(character) {
            pending_space = !output.is_empty();
        } else {
            if pending_space {
                output.push(' ');
                pending_space = false;
            }
            output.push(character);
        }
    }
    output
}

pub(super) fn atomic_json<T: serde::Serialize>(
    path: &Path,
    value: &T,
    pid: u32,
    now_ms: i64,
) -> ProfileResult<()> {
    let parent = path.parent().ok_or_else(write_error)?;
    fs::create_dir_all(parent).map_err(|source| write_error().with_source(source))?;
    let _ = butler_platform::secure_fs::restrict_directory(parent);
    let temporary = PathBuf::from(format!("{}.{}.{}.tmp", path.display(), pid, now_ms));
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|source| {
        ProfileError::new(
            ProfileCode::ProfileWriteFailed,
            "Profile could not be written.",
        )
        .with_source(source)
    })?;
    bytes.push(b'\n');
    let result = (|| {
        use std::io::Write;
        let mut options = fs::OpenOptions::new();
        options.create(true).truncate(true).write(true);
        let _ = butler_platform::secure_fs::owner_only(&mut options);
        let mut file = options.open(&temporary)?;
        file.write_all(&bytes)?;
        drop(file);
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(|source| write_error().with_source(source))
}

fn write_error() -> ProfileError {
    ProfileError::new(
        ProfileCode::ProfileWriteFailed,
        "Profile could not be written.",
    )
}
