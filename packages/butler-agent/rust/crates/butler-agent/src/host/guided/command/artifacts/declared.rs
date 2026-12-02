use std::collections::HashSet;
use std::fs;
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};

use serde_json::Value;
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;

use butler_platform::secure_fs::{self, MAX_RESULT_FILE_BYTES, MAX_RESULT_TOTAL_BYTES};

use super::{Artifact, MAX_ARTIFACTS, Publication, SpaceRefused, canonical, declared_file};

pub(super) fn declared(
    args: &serde_json::Map<String, Value>,
    data: &Path,
    workspace: &Path,
    cwd: &Path,
    requested: usize,
    inventory: &secure_fs::SecretInventory,
) -> Publication {
    let mut error = None;
    let artifacts = (|| {
        let generated = data.join("artifacts/generated");
        fs::create_dir_all(&generated).ok()?;
        let root = inventory.canonical_root(&generated).unwrap_or(generated);
        if !root.starts_with(canonical(data)) {
            return None;
        }
        let workspace_root = inventory
            .canonical_root(workspace)
            .unwrap_or_else(|_| workspace.to_path_buf());
        let mut seen = HashSet::new();
        let sources: Vec<_> = args
            .get("output_paths")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(butler_core::public_text::trim_js_whitespace)
            .filter(|path| !path.is_empty())
            .take(24)
            .filter_map(|path| source_path(path, data, cwd, &root))
            .filter(|path| seen.insert(path.clone()))
            .filter_map(|path| verified_source(&path, &workspace_root, &root, data, inventory))
            .take(MAX_ARTIFACTS)
            .collect();
        let needed = sources.iter().map(|(_, _, size)| size).sum::<u64>();
        if needed > MAX_RESULT_TOTAL_BYTES {
            error = Some(SpaceRefused { needed });
            return None;
        }
        if sources.is_empty() {
            return None;
        }
        let staging = Staging::create(data).ok()?;
        let mut remaining = MAX_RESULT_TOTAL_BYTES;
        let mut staged = Vec::with_capacity(sources.len());
        for (index, (source, mut file, _)) in sources.into_iter().enumerate() {
            let temp = staging.0.join(index.to_string());
            match copy(&mut file, &temp, remaining) {
                Ok((hash, size)) => {
                    remaining -= size;
                    staged.push((source, temp, hash, size));
                }
                Err(Stop::Full) => {
                    let needed =
                        MAX_RESULT_TOTAL_BYTES - remaining + file.stream_position().ok()?;
                    error = Some(SpaceRefused { needed });
                    return None;
                }
                Err(Stop::Failed) => {}
            }
        }
        let mut labels = HashSet::new();
        let mut artifacts = Vec::new();
        for (source, temp, hash, size) in staged {
            let Some(artifact) = publish_file(&root, &source, &temp, hash, size, inventory) else {
                continue;
            };
            if labels.insert(artifact.path.clone()) {
                artifacts.push(artifact);
            }
        }
        Some(artifacts)
    })();
    Publication {
        requested: requested.min(24),
        artifacts: artifacts.unwrap_or_default(),
        error,
    }
}

struct Staging(PathBuf);

impl Staging {
    fn create(data: &Path) -> io::Result<Self> {
        let sandbox = data.join("sandbox");
        fs::create_dir_all(&sandbox)?;
        if !fs::symlink_metadata(&sandbox)?.is_dir() {
            return Err(io::Error::from(io::ErrorKind::NotADirectory));
        }
        let base = sandbox.join("output-publish");
        match secure_fs::create_private_dir(&base) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        if !fs::symlink_metadata(&base)?.is_dir() {
            return Err(io::Error::from(io::ErrorKind::NotADirectory));
        }
        let path = base.join(uuid::Uuid::new_v4().to_string());
        secure_fs::create_private_dir(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = secure_fs::remove_tree(&self.0);
    }
}

enum Stop {
    Full,
    Failed,
}

fn copy(file: &mut fs::File, target: &Path, remaining: u64) -> Result<(String, u64), Stop> {
    let mut hash = Sha256::new();
    let mut size = 0;
    let mut chunk = vec![0_u8; 64 * 1024];
    secure_fs::replace_private(
        target,
        |output| {
            loop {
                let count = file.read(&mut chunk).map_err(|_| Stop::Failed)?;
                if count == 0 {
                    return if size == 0 { Err(Stop::Failed) } else { Ok(()) };
                }
                size += count as u64;
                if size > MAX_RESULT_FILE_BYTES {
                    return Err(Stop::Failed);
                }
                if size > remaining {
                    return Err(Stop::Full);
                }
                hash.update(&chunk[..count]);
                output
                    .write_all(&chunk[..count])
                    .map_err(|_| Stop::Failed)?;
            }
        },
        |_| Stop::Failed,
    )?;
    Ok((format!("{:x}", hash.finalize()), size))
}

fn source_path(source: &str, data: &Path, cwd: &Path, generated: &Path) -> Option<PathBuf> {
    if let Some(path) = source.strip_prefix("artifacts/generated/") {
        if Path::new(path).components().any(|part| {
            matches!(
                part,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        }) {
            return None;
        }
        let candidate = generated.join(path);
        return candidate.starts_with(generated).then_some(candidate);
    }
    for (token, base) in [
        ("${BUTLER_ARTIFACTS_DIR}", generated),
        ("$BUTLER_ARTIFACTS_DIR", generated),
        ("${BUTLER_ARTIFACT_DIR}", generated),
        ("$BUTLER_ARTIFACT_DIR", generated),
        ("${BUTLER_DATA}", data),
        ("$BUTLER_DATA", data),
    ] {
        if source == token {
            return Some(base.to_path_buf());
        }
        if let Some(suffix) = source
            .strip_prefix(token)
            .and_then(|value| value.strip_prefix('/'))
        {
            return Some(base.join(suffix));
        }
    }
    let path = Path::new(source);
    Some(if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    })
}

fn verified_source(
    path: &Path,
    workspace: &Path,
    generated: &Path,
    data: &Path,
    inventory: &secure_fs::SecretInventory,
) -> Option<(PathBuf, fs::File, u64)> {
    let scratch = data.join(butler_platform::data_paths::PROJECT_WRITE_TMP);
    let root = [workspace, generated, &scratch]
        .into_iter()
        .find(|root| path.starts_with(root))?;
    let relative = path.strip_prefix(root).ok()?;
    let file = secure_fs::open_contained(root, relative, inventory).ok()?;
    let size = file.metadata().ok()?.len();
    if size == 0 || size > MAX_RESULT_FILE_BYTES {
        return None;
    }
    Some((path.to_path_buf(), file, size))
}

// Published files are content-addressed and may be in use by another
// command. Leave completed renames in place if a later one fails.
fn publish_file(
    root: &Path,
    source: &Path,
    temp: &Path,
    hash: String,
    size: u64,
    inventory: &secure_fs::SecretInventory,
) -> Option<Artifact> {
    let directory = root.join("published").join(&hash);
    fs::create_dir_all(&directory).ok()?;
    let safe = safe_name(source.file_name()?.to_str()?);
    let destination = directory.join(safe);
    if !secure_fs::canonicalize(&directory).ok()?.starts_with(root) {
        return None;
    }
    match fs::symlink_metadata(&destination) {
        Ok(stat) => {
            if !stat.is_file() || stat.len() != size {
                return None;
            }
            let relative = destination.strip_prefix(root).ok()?;
            let mut published = secure_fs::open_contained(root, relative, inventory).ok()?;
            if digest(&mut published)? != (hash, size) {
                return None;
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            secure_fs::rename(temp, &destination).ok()?;
            secure_fs::sync_directory(&directory)
                .unwrap_or(Ok(()))
                .ok()?;
        }
        Err(_) => return None,
    }
    let published = canonical(&destination);
    let relative = published.strip_prefix(root).ok()?;
    let stat = fs::symlink_metadata(&published).ok()?;
    if !stat.is_file() || stat.file_type().is_symlink() || stat.len() == 0 {
        return None;
    }
    let label = format!(
        "artifacts/generated/{}",
        relative.to_string_lossy().replace('\\', "/")
    );
    Some(declared_file(&published, &stat, label))
}

fn safe_name(source: &str) -> String {
    let clean: String = source
        .nfc()
        .map(|ch| {
            if ch.is_alphanumeric() || "_ .@()+-[]".contains(ch) {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let clean = butler_core::public_text::trim_js_whitespace(&clean);
    let clean = if clean.is_empty() || clean == "." || clean == ".." {
        "attachment"
    } else {
        clean
    };
    clean.chars().take(120).collect()
}

fn digest(file: &mut fs::File) -> Option<(String, u64)> {
    let mut hash = Sha256::new();
    let mut size = 0;
    let mut chunk = vec![0_u8; 64 * 1024];
    loop {
        let count = file.read(&mut chunk).ok()?;
        if count == 0 {
            return Some((format!("{:x}", hash.finalize()), size));
        }
        size += count as u64;
        if size > MAX_RESULT_FILE_BYTES {
            return None;
        }
        hash.update(&chunk[..count]);
    }
}
