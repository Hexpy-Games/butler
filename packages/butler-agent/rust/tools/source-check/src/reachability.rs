//! Reject production source files outside the declared module trees.
use crate::{
    function_length::{canonical, split_package},
    modules, targets,
};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

pub(crate) fn unreached(
    root: &Path,
    sources: &[PathBuf],
    production: &BTreeSet<PathBuf>,
) -> Result<Vec<PathBuf>, String> {
    let mut test_files = BTreeSet::new();
    for entry in targets::workspace_roots(root)? {
        for module in modules::load_skipping(&entry, |_| false)? {
            let path = canonical(&module.file)?;
            if !production.contains(&path) {
                test_files.insert(path);
            }
        }
    }
    let mut missing = Vec::new();
    for source in sources {
        let relative = source.strip_prefix(root).unwrap_or(source);
        let (package, file) = split_package(relative);
        if targets::test_package(&root.join(&package)) || !file.starts_with("src/") {
            continue;
        }
        if !root.join(package).join("Cargo.toml").is_file() {
            continue;
        }
        if Path::new(&file).components().any(|part| {
            matches!(
                part.as_os_str().to_str(),
                Some("test" | "tests" | "benches")
            )
        }) {
            continue;
        }
        let path = canonical(source)?;
        if production.contains(&path) || test_files.contains(&path) {
            continue;
        }
        let contents = fs::read_to_string(source).map_err(|e| e.to_string())?;
        let parsed = syn::parse_file(&contents).map_err(|e| e.to_string())?;
        if !modules::test_only(&parsed.attrs) {
            missing.push(relative.to_owned());
        }
    }
    Ok(missing)
}

pub(crate) fn check(
    root: &Path,
    sources: &[PathBuf],
    production: &BTreeSet<PathBuf>,
) -> Result<usize, String> {
    let missing = unreached(root, sources, production)?;
    for file in &missing {
        eprintln!("UNREACHED {}", file.display());
    }
    Ok(missing.len())
}
