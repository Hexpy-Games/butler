//! Drawer items (files, documents, pages) as project sources; they always resolve to the latest version.

use std::io::Read;
use std::path::Path;

use butler_runtime::outputs::OutputStore;
use bytes::Bytes;
use serde_json::{Value, json};

use super::super::{AppApplication, GatewayApplicationError, app_error};
use super::artifacts::upload_copy;
use super::source::source_unavailable;
use crate::gateway::MessageFileRef;
use crate::gateway::application::documents::head;
use crate::gateway::application::library::project_artifact;

pub(super) fn document(project_id: &str, item: &Value) -> Value {
    let file = &item["file"];
    let updated_at = match &item["updatedAt"] {
        Value::Null => &item["capturedAt"],
        updated => updated,
    };
    let mut document = json!({
        "id":item["id"],
        "project_id":project_id,
        "revision":item["previewKey"],
        "kind":"report",
        "document_type":"library",
        "title":item["title"],
        "safe_path_label":file["safe_name"].as_str().unwrap_or_default(),
        "markdown":"",
        "updated_at":updated_at,
        "library":item,
    });
    if file.is_object() {
        document["artifact"] = artifact(project_id, item);
    }
    document
}

fn artifact(project_id: &str, item: &Value) -> Value {
    let file = &item["file"];
    let kind = match file["kind"].as_str() {
        Some("image") => "image",
        Some("text") => "document",
        _ => "file",
    };
    let mut artifact = json!({
        "id":item["id"],
        "session_id":item["session"],
        "session_title":item["sessionTitle"],
        "project_id":project_id,
        "kind":kind,
        "title":item["title"],
        "file_id":file["file_id"],
        "url":file["url"],
        "size_bytes":file["size_bytes"],
        "mime_type":file["mime_type"],
        "source_label":file["source_label"],
        "created_at":item["capturedAt"],
        "safe_path_label":file["safe_name"],
        "deliverable":true,
    });
    if let Some(revisions) = item.get("revisions") {
        artifact["revisions"] = revisions.clone();
    }
    artifact
}

pub(super) async fn read(
    application: &AppApplication,
    project_id: &str,
    id: &str,
) -> Result<Option<Value>, GatewayApplicationError> {
    let (project, id) = (project_id.to_owned(), id.to_owned());
    application
        .storage
        .read(move |db| project_artifact(db, &project, &id))
        .await
        .map_err(app_error)
}

pub(super) async fn attach(
    application: &AppApplication,
    project_id: &str,
    id: &str,
) -> Result<MessageFileRef, GatewayApplicationError> {
    let item = read(application, project_id, id)
        .await?
        .ok_or_else(source_unavailable)?;
    let title = item["title"].as_str().unwrap_or_default().to_owned();
    let (name, mime_type, bytes) = match item["kind"].as_str() {
        Some("document") => {
            let file_id = item["file"]["file_id"].as_str().unwrap_or_default();
            let (file, bytes) = application
                .download_message_file(file_id.to_owned())
                .await?
                .into_bytes()
                .await?;
            (file.safe_name, Some(file.mime_type), bytes)
        }
        Some("doc") => {
            let key = id.to_owned();
            let head = application
                .storage
                .read(move |db| head(db, &key))
                .await
                .map_err(app_error)?;
            let body = head["body"].as_str().unwrap_or_default().to_owned();
            let mime_type = Some("text/markdown".to_owned());
            (format!("{title}.md"), mime_type, Bytes::from(body))
        }
        _ => {
            let data = application.butler_data.clone();
            let output = item["output"].as_str().unwrap_or_default().to_owned();
            let (extension, bytes) =
                tokio::task::spawn_blocking(move || read_output(&data, &output))
                    .await
                    .map_err(GatewayApplicationError::internal_from)?
                    .ok()
                    .flatten()
                    .ok_or_else(source_unavailable)?;
            let name = match extension {
                Some(extension) => format!("{title}.{extension}"),
                None => title,
            };
            (name, None, bytes)
        }
    };
    upload_copy(application, name, mime_type, bytes).await
}

/// The entry file of an output's latest revision, with its extension.
fn read_output(data: &Path, id: &str) -> std::io::Result<Option<(Option<String>, Bytes)>> {
    let store = OutputStore::new(data);
    let Some(latest) = store.read(id)?.revisions.pop() else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    store
        .open_content(id, latest.revision, &latest.entry)?
        .read_to_end(&mut bytes)?;
    let extension = Path::new(&latest.entry)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_owned);
    Ok(Some((extension, Bytes::from(bytes))))
}
