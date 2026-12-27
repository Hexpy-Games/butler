//! SemVer ordering shared by updates and installed versions.

use serde_json::Value;

/// Updates offer only releases without a SemVer prerelease.
pub(super) fn eligible(value: &Value) -> bool {
    value
        .get("version")
        .and_then(Value::as_str)
        .and_then(|version| semver::Version::parse(version).ok())
        .is_some_and(|version| version.pre.is_empty())
}

pub(super) fn newest<'a>(items: impl Iterator<Item = &'a Value>) -> Option<&'a Value> {
    items.max_by(|a, b| {
        let parse = |v: &Value| {
            v["version"]
                .as_str()
                .and_then(|s| semver::Version::parse(s).ok())
        };
        match (parse(a), parse(b)) {
            (Some(a), Some(b)) => a.cmp_precedence(&b),
            _ => std::cmp::Ordering::Equal,
        }
    })
}

/// Whether a valid release version is newer; invalid versions are never offered.
pub fn version_newer(available: &str, current: &str) -> bool {
    match (
        semver::Version::parse(available),
        semver::Version::parse(current),
    ) {
        (Ok(available), Ok(current)) => available.cmp_precedence(&current).is_gt(),
        _ => false,
    }
}
