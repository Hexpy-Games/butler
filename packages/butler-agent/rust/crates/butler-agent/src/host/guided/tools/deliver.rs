//! Explicit handoff of existing files; no user-file mutation.
use super::{GuidedTools, dispatch::encoded};
use butler_core::json::JsonDocument;
use butler_platform::secure_fs::{self, MAX_RESULT_FILE_BYTES, StageRefusal, StageSource};
use butler_turn::btcc::{ModelRoundToolCall, ToolExecutionError};
use serde_json::{Value, json};
use std::path::{Component, Path, PathBuf};

const UNAVAILABLE: &str = "Deliver an existing regular file of at most 50 MB inside the active workspace, or an artifacts/ label from a tool result.";

pub(super) async fn execute(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
) -> Result<JsonDocument, ToolExecutionError> {
    let workspace = owner.active_workspace_path();
    let data = owner.binding.butler_data.clone();
    let turn = owner.binding.turn_id.clone();
    let inventory = owner
        .binding
        .workspace_reference
        .as_ref()
        .and_then(butler_turn::workspace::WorkspaceReference::read_inventory);
    let lease = secure_fs::StageScope::for_operation(&data, &turn);
    let files = call.arguments.get("files").cloned().unwrap_or(Value::Null);
    let result = tokio::task::spawn_blocking(move || {
        let _lease = lease;
        collect(&workspace, &data, &turn, &files, inventory)
    })
    .await;
    encoded(&result.unwrap_or_else(|_| unavailable("")))
}

impl GuidedTools {
    /// Files a final reply shows as Markdown images, checked and staged exactly
    /// like `deliver_files` paths. Targets that fail the check are skipped.
    pub(crate) async fn shown_files(&self, labels: Vec<String>) -> Vec<Value> {
        let workspace = self.active_workspace_path();
        let data = self.binding.butler_data.clone();
        let turn = self.binding.turn_id.clone();
        let inventory = self
            .binding
            .workspace_reference
            .as_ref()
            .and_then(butler_turn::workspace::WorkspaceReference::read_inventory);
        let lease = secure_fs::StageScope::for_operation(&data, &turn);
        tokio::task::spawn_blocking(move || {
            let _lease = lease;
            let inventory = inventory.unwrap_or_else(|| secure_fs::SecretInventory::cached(&data));
            labels
                .iter()
                .filter_map(|label| checked(&workspace, &data, &turn, label, &inventory))
                .collect()
        })
        .await
        .unwrap_or_default()
    }
}

fn unavailable(path: &str) -> Value {
    json!({"ok":false,"error":"deliver_file_unavailable","path":path,"message":UNAVAILABLE})
}
fn collect(
    workspace: &Path,
    data: &Path,
    turn: &str,
    files: &Value,
    inventory: Option<std::sync::Arc<secure_fs::SecretInventory>>,
) -> Value {
    let inventory = inventory.unwrap_or_else(|| secure_fs::SecretInventory::cached(data));
    let Some(files) = files.as_array().filter(|f| !f.is_empty() && f.len() <= 12) else {
        return unavailable("");
    };
    let mut sources = Vec::new();
    let mut details = Vec::new();
    for item in files {
        let path = item["path"].as_str().unwrap_or("");
        let Some((original, source, file, size)) =
            contained(workspace, data, path, &inventory, MAX_RESULT_FILE_BYTES)
        else {
            return unavailable(path);
        };
        let title = item["title"]
            .as_str()
            .unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path));
        if title.chars().count() > 200 {
            return unavailable(path);
        }
        sources.push(StageSource {
            path: original.clone(),
            file,
            size,
        });
        details.push((path, title, original, source, size));
    }
    let staged = match secure_fs::stage_deliveries(data, turn, sources) {
        Ok(staged) => staged,
        Err(StageRefusal::Full { needed, available }) => {
            return json!({
                "ok": false, "error": "deliver_space_full", "needed_bytes": needed, "available_bytes": available,
                "message": "These files do not fit in the delivery space. Nothing was delivered. Deliver fewer or smaller files."
            });
        }
        Err(StageRefusal::Io(_)) => return unavailable(""),
    };
    let mut artifacts = Vec::new();
    let mut delivered = Vec::new();
    for ((path, title, original, source, size), target) in details.into_iter().zip(staged) {
        let Some(mut artifact) = artifact(path, &source, &original, &target, size) else {
            return unavailable(path);
        };
        artifact["title"] = json!(title);
        artifacts.push(artifact);
        delivered.push(json!({"path":path,"title":title}));
    }
    json!({"ok":true,"delivered":delivered,"artifacts":artifacts})
}
/// A regular file within `limit` bytes inside the active workspace (or an
/// `artifacts/` label under Butler data), opened without following links:
/// its full path, its workspace-relative label, the open file and its size.
pub(super) fn contained(
    workspace: &Path,
    data: &Path,
    label: &str,
    inventory: &secure_fs::SecretInventory,
    limit: u64,
) -> Option<(PathBuf, String, std::fs::File, u64)> {
    let label = label.replace('\\', "/");
    let artifact = label.starts_with("artifacts/");
    let raw_root = if artifact { data } else { workspace };
    let root = inventory.canonical_root(raw_root).ok()?;
    let path = Path::new(&label);
    let relative = if path.is_absolute() {
        path.strip_prefix(raw_root)
            .or_else(|_| path.strip_prefix(&root))
            .ok()?
    } else {
        path
    };
    if relative.as_os_str().is_empty() || label.contains('\0') {
        return None;
    }
    if relative
        .components()
        .any(|part| !matches!(part, Component::Normal(_)))
    {
        return None;
    }
    let file = secure_fs::open_contained(&root, relative, inventory).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > limit {
        return None;
    }
    let source = relative.to_str()?.replace('\\', "/");
    Some((root.join(relative), source, file, metadata.len()))
}
fn checked(
    workspace: &Path,
    data: &Path,
    turn: &str,
    label: &str,
    inventory: &secure_fs::SecretInventory,
) -> Option<Value> {
    let (original, source, file, size) =
        contained(workspace, data, label, inventory, MAX_RESULT_FILE_BYTES)?;
    let mut staged = secure_fs::stage_deliveries(
        data,
        turn,
        vec![StageSource {
            path: original.clone(),
            file,
            size,
        }],
    )
    .ok()?;
    artifact(label, &source, &original, &staged.pop()?, size)
}

fn artifact(label: &str, source: &str, original: &Path, target: &Path, size: u64) -> Option<Value> {
    Some(
        json!({"path":source,"staged_path":target.to_str()?,"origin_path":original.to_str()?,
        "source":source,"deliverable":true,"size_bytes":size,"mime_type":super::super::journal::mime_for(label)}),
    )
}
