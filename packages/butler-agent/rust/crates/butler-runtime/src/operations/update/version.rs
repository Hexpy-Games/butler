//! SemVer ordering shared by updates and installed versions.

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
