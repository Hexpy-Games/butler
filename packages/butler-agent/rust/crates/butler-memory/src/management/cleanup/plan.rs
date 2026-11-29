use super::{CleanupItem, files, safety};
use std::{fs, io, path::Path};
use tokio_util::sync::CancellationToken;

/// Folders and files of the pre-generation layout.
pub(super) const OLD_LAYOUT: [&str; 8] = [
    "db",
    "hot",
    "conversations",
    "query",
    "logs",
    "user-profile.md",
    "sleep-cycle-summary.jsonl",
    "metadata.sqlite",
];

pub(in crate::management) fn analyze(
    memory: &Path,
    active: &str,
    descriptor: &[u8],
    manifest: &[u8],
    token: &CancellationToken,
) -> io::Result<Vec<CleanupItem>> {
    let mut items = Vec::new();
    let generations = memory.join("generations");
    let references = manifest_references(&generations, active);
    let pending = pending_reset(memory)?;
    let serving = without_migration_note(manifest);
    for entry in fs::read_dir(&generations)? {
        safety::cancelled(token)?;
        let entry = entry?;
        let id = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let bytes = match files(&path, token) {
            Ok(measured) => measured.bytes,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
            Err(_) => {
                items.push(CleanupItem {
                    name: format!("generations/{id}"),
                    allocated_bytes: None,
                    outcome: "kept".into(),
                    reason: "unreadable_or_linked_artifact".into(),
                });
                continue;
            }
        };
        let empty = entry.file_type()?.is_dir() && fs::read_dir(&path)?.next().is_none();
        let referenced = contains(descriptor, &id)
            || contains(&serving, &id)
            || references
                .as_ref()
                .is_some_and(|values| values.iter().any(|value| contains(value, &id)));
        let reason = if id == active {
            "active_generation"
        } else if pending.as_deref() == Some(&id) {
            "pending_reset_generation"
        } else if crate::cognition::generation_reader_pinned(&path) {
            "generation_reader_pinned"
        } else if references.is_none() {
            "manifest_reference_inventory_unavailable"
        } else if referenced {
            "descriptor_or_manifest_reference"
        } else if super::validate_id(&id).is_ok() {
            if empty {
                "unpublished_empty_generation"
            } else {
                "unreferenced_generation"
            }
        } else {
            "invalid_generation_identity"
        };
        items.push(CleanupItem {
            name: format!("generations/{id}"),
            allocated_bytes: bytes,
            outcome: "kept".into(),
            reason: reason.into(),
        });
        // Nested snapshots/evidence are counted in their generation, never twice.
    }
    // Cleanup runs only under an active v2 generation, and then nothing reads
    // the pre-generation layout.
    for name in OLD_LAYOUT {
        if fs::symlink_metadata(memory.join(name))
            .map_or_else(|error| error.kind() != io::ErrorKind::NotFound, |_| true)
        {
            items.push(measured_artifact(memory, name, token)?);
        }
    }
    items.extend(super::nested::analyze(
        memory, active, descriptor, manifest, token,
    )?);
    items.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(items)
}

pub(super) fn contains(bytes: &[u8], id: &str) -> bool {
    serde_json::from_slice::<serde_json::Value>(bytes).map_or(true, |value| references(&value, id))
}
fn references(value: &serde_json::Value, id: &str) -> bool {
    match value {
        serde_json::Value::String(text) => text.contains(id),
        serde_json::Value::Array(values) => values.iter().any(|value| references(value, id)),
        serde_json::Value::Object(values) => values.values().any(|value| references(value, id)),
        _ => false,
    }
}

/// The active manifest without its note of a finished schema migration. The
/// note names the generation that was migrated; nothing reads that
/// generation through it.
fn without_migration_note(manifest: &[u8]) -> Vec<u8> {
    let Ok(serde_json::Value::Object(mut fields)) =
        serde_json::from_slice::<serde_json::Value>(manifest)
    else {
        return manifest.to_vec();
    };
    fields.remove("schema_migration");
    serde_json::to_vec(&fields).unwrap_or_else(|_| manifest.to_vec())
}

fn manifest_references(generations: &Path, active: &str) -> Option<Vec<Vec<u8>>> {
    let mut references = Vec::new();
    for entry in fs::read_dir(generations).ok()? {
        let entry = entry.ok()?;
        if entry.file_name() == active {
            continue;
        }
        let path = entry.path().join("manifest.json");
        crate::cognition::ensure_data_authority(generations, &[&path]).ok()?;
        match fs::read(path) {
            Ok(bytes) => {
                let manifest = serde_json::from_slice::<serde_json::Value>(&bytes).ok()?;
                if manifest.get("state").and_then(serde_json::Value::as_str) == Some("building") {
                    references.push(bytes);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }
    }
    Some(references)
}

/// A pre-generation path; kept only when it cannot be measured (a link or an
/// unreadable entry).
fn measured_artifact(
    memory: &Path,
    name: &str,
    token: &CancellationToken,
) -> io::Result<CleanupItem> {
    let (allocated_bytes, reason) = match files(&memory.join(name), token) {
        Ok(measured) => (measured.bytes, "unreferenced_artifact"),
        Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
        Err(_) => (None, "unreadable_or_linked_artifact"),
    };
    Ok(CleanupItem {
        name: name.into(),
        allocated_bytes,
        outcome: "kept".into(),
        reason: reason.into(),
    })
}

fn pending_reset(memory: &Path) -> io::Result<Option<String>> {
    let path = memory.join("management/reset-pending.json");
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let id: String = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    super::validate_id(&id)?;
    let bytes = match fs::read(
        memory
            .join("management/resets")
            .join(&id)
            .join("receipt.json"),
    ) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let receipt: serde_json::Value = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
    Ok(
        (receipt.get("phase").and_then(serde_json::Value::as_str) == Some("preparing"))
            .then_some(id),
    )
}
