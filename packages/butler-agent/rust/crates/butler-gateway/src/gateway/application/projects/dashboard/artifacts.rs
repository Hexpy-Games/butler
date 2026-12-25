//! Exact published-artifact reads and explicit copy-through attachment.

use bytes::Bytes;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::super::{AppApplication, AppStorageError, GatewayApplicationError, app_error};
use super::contracts::{
    AppProjectDashboardPageQuery, invalid_cursor, invalid_request, source_changed,
};
use super::cursor::{self, ArtifactCursor};
use super::project::read_project;
use crate::gateway::{AppFileUpload, MessageFileRef};
use butler_core::public_text::sanitize_public_text;

/// A reply that reached the chat: what Butler published.
const DELIVERED_REPLY: &str = "m.role='assistant' AND m.status='delivered' AND \
     NOT (m.safe_error_code IS NOT NULL AND m.safe_error_code IN \
     ('app_turn_queue_failed','goal_completion_incomplete'))";

pub(super) async fn get(
    application: &AppApplication,
    project_id: &str,
    query: AppProjectDashboardPageQuery,
) -> Result<Value, GatewayApplicationError> {
    if !(1..=100).contains(&query.limit) {
        return Err(invalid_request());
    }
    let _project = read_project(application, project_id).await?;
    let cursor = query
        .cursor
        .as_deref()
        .map(cursor::decode::<ArtifactCursor>)
        .transpose()?;
    if cursor
        .as_ref()
        .is_some_and(|cursor| cursor.project_id != project_id || cursor.rowid == 0)
    {
        return Err(invalid_cursor());
    }
    let project_key = project_id.to_owned();
    let before_rowid = cursor.as_ref().map_or(i64::MAX, |cursor| {
        i64::try_from(cursor.rowid).unwrap_or(i64::MAX)
    });
    let before_file = cursor
        .as_ref()
        .map_or_else(String::new, |cursor| cursor.file_id.clone());
    let limit = query.limit;
    let from_user = query.from_user;
    let rows = application
        .storage
        .read(move |db| {
            read_artifact_page(
                db,
                &project_key,
                before_rowid,
                &before_file,
                limit,
                from_user,
            )
        })
        .await
        .map_err(app_error)?;
    let selected = rows.iter().take(query.limit).collect::<Vec<_>>();
    let next_cursor = (rows.len() > query.limit)
        .then(|| {
            selected.last().and_then(|row| {
                cursor::encode(&ArtifactCursor {
                    project_id: project_id.to_owned(),
                    rowid: row.message_rowid,
                    file_id: row.file.id.clone(),
                })
                .ok()
            })
        })
        .flatten();
    let items = selected
        .iter()
        .map(|row| artifact_summary(row, project_id, from_user))
        .collect::<Result<Vec<_>, _>>()
        .map_err(app_error)?;
    Ok(json!({
        "items":items,
        "nextCursor":next_cursor,
    }))
}

pub(super) async fn attach(
    application: &AppApplication,
    project_id: &str,
    artifact_id: &str,
    revision: &str,
) -> Result<MessageFileRef, GatewayApplicationError> {
    let id = artifact_id.to_owned();
    let project_key = project_id.to_owned();
    let artifact = application
        .storage
        .read(move |db| read_artifact(db, &project_key, &id))
        .await
        .map_err(app_error)?
        .ok_or_else(source_unavailable)?;
    if artifact.revision != revision {
        return Err(source_changed("Source changed. Reload it."));
    }
    let (file, bytes) = application
        .download_message_file(artifact.file.file_id.clone())
        .await?
        .into_bytes()
        .await?;
    if bytes.len() as u64 != file.size_bytes || digest(&bytes) != revision {
        return Err(source_changed("Source changed. Reload it."));
    }
    upload_copy(application, file.safe_name, Some(file.mime_type), bytes).await
}

/// Uploads a copy for the composer. A copy is not a new attachment of the user's.
pub(super) async fn upload_copy(
    application: &AppApplication,
    name: String,
    mime_type: Option<String>,
    bytes: Bytes,
) -> Result<MessageFileRef, GatewayApplicationError> {
    application
        .upload_message_file(AppFileUpload {
            browser_tab: None,
            owner_session_id: None,
            name,
            mime_type,
            bytes,
            copied: true,
        })
        .await
}

struct ArtifactRow {
    message_rowid: u64,
    message_id: String,
    session_id: String,
    turn_id: Option<String>,
    session_title: String,
    file: crate::gateway::application::AppMessageFileSnapshot,
}

fn read_artifact_page(
    db: &Connection,
    project_id: &str,
    before_rowid: i64,
    before_file: &str,
    limit: usize,
    from_user: bool,
) -> Result<Vec<ArtifactRow>, AppStorageError> {
    let role = if from_user {
        "m.role='user' AND f.copied=0"
    } else {
        DELIVERED_REPLY
    };
    let mut statement = db
        .prepare(&format!(
            "SELECT m.rowid,m.id,c.id,m.turn_id,c.title,f.id,f.kind,f.mime_type,\
             f.safe_name,f.size_bytes,f.sha256,f.storage_name,f.created_at,f.source_label,f.deliverable,f.title,f.width,f.height \
             FROM chats c CROSS JOIN app_message_owners mo ON mo.chat_id=c.id \
             CROSS JOIN messages m ON m.chat_id=mo.source_chat_id AND m.rowid BETWEEN mo.first_rowid AND mo.last_rowid \
             JOIN message_attachments a ON a.message_id=m.id \
             JOIN message_files f ON f.id=a.file_id WHERE c.project_id=?1 \
             AND {role} \
             AND (m.rowid<?2 OR (m.rowid=?2 AND f.id<?3)) \
             ORDER BY m.rowid DESC,f.id DESC LIMIT ?4"
        ))
        .map_err(AppStorageError::sqlite)?;
    statement
        .query_map(
            params![project_id, before_rowid, before_file, limit + 1],
            |row| {
                let file = crate::gateway::application::AppMessageFileSnapshot {
                    title: row.get(15)?,
                    width: row.get(16)?,
                    height: row.get(17)?,
                    source_label: row.get(13)?,
                    deliverable: row.get(14)?,
                    id: row.get(5)?,
                    owner_session_id: None,
                    message_id: None,
                    kind: row.get(6)?,
                    mime_type: row.get(7)?,
                    safe_name: row.get(8)?,
                    size_bytes: row.get(9)?,
                    sha256: row.get(10)?,
                    storage_name: row.get(11)?,
                    created_at: row.get(12)?,
                };
                Ok(ArtifactRow {
                    message_rowid: u64::try_from(row.get::<_, i64>(0)?.max(0)).unwrap_or_default(),
                    message_id: row.get(1)?,
                    session_id: row.get(2)?,
                    turn_id: row.get(3)?,
                    session_title: row.get(4)?,
                    file,
                })
            },
        )
        .map_err(AppStorageError::sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(AppStorageError::sqlite)
}

fn artifact_summary(
    row: &ArtifactRow,
    project_id: &str,
    uploaded: bool,
) -> Result<Value, AppStorageError> {
    let file = super::super::super::read_model::message_file_ref(&row.file)?;
    let id = format!("artifact-{}", file.file_id);
    Ok(artifact_value(ArtifactValueInput {
        file: &file,
        id: &id,
        session_id: &row.session_id,
        project_id,
        message_id: &row.message_id,
        turn_id: row.turn_id.as_deref(),
        session_title: &row.session_title,
        revision: &file.sha256,
        uploaded,
    }))
}

#[derive(Clone, Copy)]
struct ArtifactValueInput<'a> {
    file: &'a MessageFileRef,
    id: &'a str,
    session_id: &'a str,
    project_id: &'a str,
    message_id: &'a str,
    turn_id: Option<&'a str>,
    session_title: &'a str,
    revision: &'a str,
    uploaded: bool,
}

fn artifact_value(input: ArtifactValueInput<'_>) -> Value {
    let ArtifactValueInput {
        file,
        id,
        session_id,
        project_id,
        message_id,
        turn_id,
        session_title,
        revision,
        uploaded,
    } = input;
    json!({
        "id":id,
        "session_id":session_id,
        "project_id":project_id,
        "message_id":message_id,
        "turn_id":turn_id,
        "file_id":file.file_id,
        "kind":artifact_kind(file, uploaded),
        "title":sanitize_public_text(&file.safe_name, ""),
        "safe_path_label":sanitize_public_text(&file.safe_name, ""),
        "url":file.url,
        "size_bytes":file.size_bytes,
        "created_at":file.created_at,
        "open_action":"route",
        "session_title":sanitize_public_text(session_title, ""),
        "revision":revision,
        "mime_type":file.mime_type,
    })
}

fn artifact_kind(file: &MessageFileRef, uploaded: bool) -> &'static str {
    let name = file.safe_name.to_ascii_lowercase();
    let mime = file.mime_type.to_ascii_lowercase();
    if matches!(file.kind, crate::gateway::MessageFileKind::Image) {
        "image"
    } else if uploaded {
        // The user's own page is untrusted and shows as source.
        "attachment"
    } else if mime == "text/csv" || name.ends_with(".csv") {
        "csv_file"
    } else if mime == "text/tab-separated-values" || name.ends_with(".tsv") {
        "table_file"
    } else if mime == "application/pdf" {
        "report"
    } else if matches!(file.kind, crate::gateway::MessageFileKind::Text) {
        "document"
    } else if [
        ".ts", ".tsx", ".js", ".jsx", ".py", ".go", ".rs", ".java", ".kt",
    ]
    .iter()
    .any(|extension| name.ends_with(extension))
    {
        "code"
    } else {
        "file"
    }
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) struct DashboardArtifact {
    pub id: String,
    pub file: MessageFileRef,
    pub session_id: String,
    pub message_id: String,
    pub turn_id: Option<String>,
    pub session_title: String,
    pub project_id: String,
    pub revision: String,
    pub uploaded: bool,
}

pub(super) fn artifact_json(artifact: &DashboardArtifact) -> Value {
    artifact_value(ArtifactValueInput {
        file: &artifact.file,
        id: &artifact.id,
        session_id: &artifact.session_id,
        project_id: &artifact.project_id,
        message_id: &artifact.message_id,
        turn_id: artifact.turn_id.as_deref(),
        session_title: &artifact.session_title,
        revision: &artifact.revision,
        uploaded: artifact.uploaded,
    })
}

/// A published or attached file as a project source.
pub(super) fn artifact_document(artifact: &DashboardArtifact) -> Value {
    let title = sanitize_public_text(&artifact.file.safe_name, "");
    json!({
        "id":artifact.id,
        "project_id":artifact.project_id,
        "revision":artifact.revision,
        "kind":"report",
        "document_type":"artifact",
        "title":title,
        "safe_path_label":title,
        "markdown":"",
        "updated_at":artifact.file.created_at,
        "artifact":artifact_json(artifact),
    })
}

pub(super) fn read_artifact(
    db: &Connection,
    project_id: &str,
    artifact_id: &str,
) -> Result<Option<DashboardArtifact>, AppStorageError> {
    let Some(file_id) = artifact_id.strip_prefix("artifact-") else {
        return Ok(None);
    };
    let row = db
        .query_row(
            &format!(
            "SELECT m.id,c.id,m.turn_id,c.title, f.id,f.kind,f.mime_type,\
             f.safe_name,f.size_bytes,f.sha256,f.storage_name,f.created_at,f.source_label,f.deliverable,f.title,f.width,f.height,m.role FROM chats c \
             CROSS JOIN app_message_owners mo ON mo.chat_id=c.id \
             CROSS JOIN messages m ON m.chat_id=mo.source_chat_id AND m.rowid BETWEEN mo.first_rowid AND mo.last_rowid JOIN message_attachments a ON a.message_id=m.id \
             JOIN message_files f ON f.id=a.file_id WHERE c.project_id=?1 AND f.id=?2 \
             AND (m.role='user' OR ({DELIVERED_REPLY})) \
             ORDER BY m.rowid DESC LIMIT 1"
            ),
            params![project_id, file_id],
            |row| {
                let file_id: String = row.get(4)?;
                let kind: String = row.get(5)?;
                let mime_type: String = row.get(6)?;
                let safe_name: String = row.get(7)?;
                let size_bytes: u64 = row.get(8)?;
                let sha256: String = row.get(9)?;
                let storage_name: String = row.get(10)?;
                let created_at: String = row.get(11)?;
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, String>(3)?,
                    crate::gateway::application::AppMessageFileSnapshot {
                        title: row.get(14)?,
                        width: row.get(15)?,
                        height: row.get(16)?,
                        source_label: row.get(12)?,
                        deliverable: row.get(13)?,
                        id: file_id,
                        owner_session_id: None,
                        message_id: None,
                        kind,
                        mime_type,
                        safe_name,
                        size_bytes,
                        sha256: sha256.clone(),
                        storage_name,
                        created_at,
                    },
                    sha256,
                    row.get::<_, String>(17)? == "user",
                ))
            },
        )
        .optional()
        .map_err(AppStorageError::sqlite)?;
    let Some((message_id, session_id, turn_id, session_title, file_row, revision, uploaded)) = row
    else {
        return Ok(None);
    };
    let file = super::super::super::read_model::message_file_ref(&file_row)?;
    Ok(Some(DashboardArtifact {
        id: format!("artifact-{}", file.file_id),
        file,
        session_id,
        message_id,
        turn_id,
        session_title: sanitize_public_text(&session_title, ""),
        project_id: project_id.to_owned(),
        revision,
        uploaded,
    }))
}

fn source_unavailable() -> GatewayApplicationError {
    GatewayApplicationError::Public {
        status: 404,
        code: "source_unavailable".into(),
        message: "Source unavailable.".into(),
        source: None,
    }
}
