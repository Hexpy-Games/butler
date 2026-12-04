//! Bounded guided generated-artifact observation and declared publication.

mod declared;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, SecondsFormat, Utc};
use serde::Serialize;
use serde_json::Value;

use butler_core::locale::LocaleCollation;
use butler_platform::secure_fs;

const MAX_FILES: usize = 20_000;
const MAX_DEPTH: usize = 8;
pub(super) const MAX_ARTIFACTS: usize = 12;

#[derive(Clone, Debug, Serialize)]
pub(super) struct Artifact {
    pub path: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub deliverable: bool,
    pub artifact_kind: &'static str,
    pub size_bytes: u64,
    pub modified_at: String,
}

#[derive(Default)]
pub(super) struct Snapshot(HashMap<String, String>);

pub(super) fn changed(before: &Snapshot, after: &Snapshot) -> Vec<String> {
    let mut paths: Vec<_> = before
        .0
        .keys()
        .chain(after.0.keys())
        .filter(|path| before.0.get(*path) != after.0.get(*path))
        .map(|path| format!("artifacts/generated/{path}"))
        .collect();
    paths.sort();
    paths.dedup();
    paths
}

pub(super) struct Publication {
    pub requested: usize,
    pub artifacts: Vec<Artifact>,
    pub error: Option<SpaceRefused>,
}

pub(super) struct SpaceRefused {
    pub needed: u64,
}

struct File {
    relative: String,
    path: PathBuf,
    fingerprint: String,
    size: u64,
    modified: std::time::SystemTime,
}

pub(super) fn snapshot(data: &Path, inventory: &secure_fs::SecretInventory) -> Snapshot {
    Snapshot(
        scan(data, inventory)
            .into_iter()
            .map(|file| (file.relative, file.fingerprint))
            .collect(),
    )
}

pub(super) fn publish(
    args: &serde_json::Map<String, Value>,
    data: &Path,
    workspace: &Path,
    cwd: &Path,
    before: Option<&Snapshot>,
    success: bool,
    inventory: &secure_fs::SecretInventory,
) -> Publication {
    let requested = args
        .get("output_paths")
        .and_then(Value::as_array)
        .map(|paths| {
            paths
                .iter()
                .filter_map(Value::as_str)
                .filter(|path| !butler_core::public_text::trim_js_whitespace(path).is_empty())
                .count()
        })
        .unwrap_or(0);
    if !success {
        return Publication {
            requested,
            artifacts: Vec::new(),
            error: None,
        };
    }
    if requested > 0 {
        return declared::declared(args, data, workspace, cwd, requested, inventory);
    }
    let Some(before) = before else {
        return Publication {
            requested: 0,
            artifacts: Vec::new(),
            error: None,
        };
    };
    Publication {
        requested: 0,
        artifacts: scan(data, inventory)
            .into_iter()
            .filter(|file| file.size > 0 && before.0.get(&file.relative) != Some(&file.fingerprint))
            .filter(|file| contained(data, file, inventory))
            .take(MAX_ARTIFACTS)
            .map(|file| artifact(&file))
            .collect(),
        error: None,
    }
}

fn scan(data: &Path, inventory: &secure_fs::SecretInventory) -> Vec<File> {
    let root = data.join("artifacts/generated");
    if !root.exists() {
        return Vec::new();
    }
    let root = inventory.canonical_root(&root).unwrap_or(root);
    let mut result = Vec::new();
    let mut count = 0;
    let collator = LocaleCollation::new("en-US").ok();
    visit(&root, &root, 0, &mut count, &mut result, collator.as_ref());
    result
}

/// A changed file is published only when a contained read can open it.
fn contained(data: &Path, file: &File, inventory: &secure_fs::SecretInventory) -> bool {
    let root = data.join("artifacts/generated");
    let root = inventory.canonical_root(&root).unwrap_or(root);
    secure_fs::open_contained(&root, Path::new(&file.relative), inventory).is_ok()
}

fn visit(
    root: &Path,
    dir: &Path,
    depth: usize,
    count: &mut usize,
    out: &mut Vec<File>,
    collator: Option<&LocaleCollation>,
) {
    if depth > MAX_DEPTH || *count >= MAX_FILES {
        return;
    }
    let Ok(read) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = read.flatten().collect();
    entries.sort_by(|a, b| {
        let left = a.file_name().to_string_lossy().into_owned();
        let right = b.file_name().to_string_lossy().into_owned();
        collator.map_or_else(
            || left.cmp(&right),
            |collator| collator.compare(&left, &right),
        )
    });
    for entry in entries {
        if *count >= MAX_FILES {
            return;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            visit(root, &entry.path(), depth + 1, count, out, collator);
            continue;
        }
        if !kind.is_file() {
            continue;
        }
        *count += 1;
        // `root` is canonical and `file_type` does not follow links, so a
        // directory entry's path is already canonical; metadata is enough
        // for a fingerprint, and only published files are opened.
        let path = entry.path();
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let Ok(stat) = entry.metadata() else {
            continue;
        };
        let modified = stat.modified().unwrap_or(std::time::UNIX_EPOCH);
        out.push(File {
            relative: relative.to_string_lossy().replace('\\', "/"),
            path,
            fingerprint: format!(
                "{}:{}:{}:{}",
                file_id(&stat),
                stat.len(),
                millis(modified),
                change_millis(&stat)
            ),
            size: stat.len(),
            modified,
        });
    }
}

fn artifact(file: &File) -> Artifact {
    Artifact {
        deliverable: false,
        path: format!("artifacts/generated/{}", file.relative),
        artifact_kind: kind(&file.path),
        size_bytes: file.size,
        modified_at: iso(file.modified),
    }
}
fn kind(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "csv" => "csv_file",
        "tsv" => "table_file",
        "png" | "jpg" | "jpeg" | "webp" | "svg" | "pdf" => "chart_file",
        _ => "file",
    }
}
fn canonical(path: &Path) -> PathBuf {
    butler_platform::secure_fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}
fn iso(value: std::time::SystemTime) -> String {
    DateTime::<Utc>::from(value).to_rfc3339_opts(SecondsFormat::Millis, true)
}
fn millis(value: std::time::SystemTime) -> u128 {
    value
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |v| v.as_millis())
}
/// When the file's status last changed, in epoch milliseconds (0 when the
/// host does not report it).
fn change_millis(stat: &fs::Metadata) -> i128 {
    secure_fs::identity(stat).changed.map_or(0, |time| {
        i128::from(time.seconds) * 1000 + i128::from(time.nanoseconds) / 1_000_000
    })
}
/// `<device>:<inode>`, or empty where the host has no file ids.
fn file_id(stat: &fs::Metadata) -> String {
    secure_fs::identity(stat)
        .id
        .map(|id| format!("{}:{}", id.device, id.inode))
        .unwrap_or_default()
}

fn declared_file(path: &Path, stat: &fs::Metadata, label: String) -> Artifact {
    Artifact {
        deliverable: false,
        path: label,
        artifact_kind: kind(path),
        size_bytes: stat.len(),
        modified_at: iso(stat.modified().unwrap_or(std::time::UNIX_EPOCH)),
    }
}
