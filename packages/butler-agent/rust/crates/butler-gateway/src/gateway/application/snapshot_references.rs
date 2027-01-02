use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::message_visibility::imported_message;
use super::{AppQuoteSource, AppStorageError, ClaimedNativeSnapshot};
use crate::gateway::MessageContentPart;

/// Each referenced project once, in first-mention order: its current name and folder, or
/// `unavailable` with the sent name when it was deleted or archived. One primary-key read per project.
pub(super) fn project_references(
    db: &Connection,
    content: Option<&crate::gateway::MessageContent>,
) -> Result<Value, AppStorageError> {
    let mut seen = HashSet::new();
    let mut resolved = Vec::new();
    for part in content.into_iter().flat_map(|content| &content.parts) {
        let MessageContentPart::ProjectRef {
            project_id,
            title_snapshot,
            ..
        } = part
        else {
            continue;
        };
        if !seen.insert(project_id) {
            continue;
        }
        let project = db
            .query_row(
                "SELECT display_name,workspace_path,ledger_project_id FROM projects WHERE id=?1 AND archived=0",
                [project_id],
                |row| {
                    Ok(
                        json!({"projectId":project_id,"title":row.get::<_, String>(0)?,
                        "status":"available","workspacePath":row.get::<_, String>(1)?,
                        "ledgerProjectId":row.get::<_, Option<String>>(2)?}),
                    )
                },
            )
            .optional()
            .map_err(AppStorageError::sqlite)?;
        resolved.push(project.unwrap_or_else(
            || json!({"projectId":project_id,"title":title_snapshot,"status":"unavailable"}),
        ));
    }
    Ok(Value::Array(resolved))
}

pub(super) fn quote_sources(
    db: &Connection,
    snapshot: &ClaimedNativeSnapshot,
) -> Result<HashMap<String, AppQuoteSource>, AppStorageError> {
    let mut sources = HashMap::new();
    let mut seen = HashSet::new();
    for quote in snapshot.content_parts.iter().flat_map(|content| {
        content
            .extra
            .get("quotes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
    }) {
        let Some(id) = quote
            .pointer("/source/message_id")
            .and_then(Value::as_str)
            .filter(|id| seen.insert(*id))
        else {
            continue;
        };
        let source = db
            .query_row(
                concat!(
                    "SELECT CASE WHEN ",
                    imported_message!(),
                    " THEN 'imported record' ELSE m.role END, m.turn_id, m.created_at \
                     FROM app_owned_messages m WHERE m.id=?1 AND m.chat_id=?2"
                ),
                params![id, snapshot.chat_id],
                |row| {
                    Ok(AppQuoteSource {
                        role: row.get(0)?,
                        turn_id: row.get(1)?,
                        created_at: row.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(AppStorageError::sqlite)?;
        if let Some(source) = source {
            sources.insert(id.to_owned(), source);
        }
    }
    Ok(sources)
}
