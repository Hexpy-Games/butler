//! Read-only App projections consumed by scheduled New Chat Briefing.

mod suggestions;
pub use suggestions::{AppSuggestionChat, AppSuggestionContext, read_suggestion_context};

use crate::gateway::application::message_visibility::untouched_import;
use butler_platform::sqlite;
use std::{collections::HashSet, path::Path};

use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde_json::{Map, Value};

#[derive(Clone, Debug, PartialEq)]
pub struct AppNewChatBriefingProject {
    pub id: String,
    pub display_name: String,
    pub ledger_project_id: Option<String>,
    pub recent_session_titles: Vec<String>,
}

/// The App database could not be read for new-chat briefing projects; the
/// SQLite error is the source.
#[derive(Debug, thiserror::Error)]
#[error("App project snapshot could not be read")]
pub struct AppNewChatBriefingReadError(#[from] rusqlite::Error);

pub fn read_new_chat_briefing_settings(database_path: &Path) -> Value {
    if !database_path.exists() {
        return Value::Object(Map::new());
    }
    let Ok(database) = sqlite::open_with_flags(database_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
    else {
        return Value::Object(Map::new());
    };
    if database
        .busy_timeout(std::time::Duration::from_secs(5))
        .is_err()
    {
        return Value::Object(Map::new());
    }
    let settings = read_settings(&database);
    drop(database);
    settings
}

pub fn read_new_chat_briefing_projects(
    database_path: &Path,
) -> Result<Option<Vec<AppNewChatBriefingProject>>, AppNewChatBriefingReadError> {
    if !database_path.exists() {
        return Ok(None);
    }
    let database = sqlite::open_with_flags(database_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(AppNewChatBriefingReadError)?;
    database.busy_timeout(std::time::Duration::from_secs(5))?;
    let projects = read_projects(&database)?;
    drop(database);
    Ok(Some(projects))
}

fn read_settings(database: &Connection) -> Value {
    let encoded = database
        .query_row(
            "SELECT value_json FROM app_settings WHERE key = 'settings'",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .ok()
        .flatten();
    let settings = encoded
        .as_deref()
        .and_then(|encoded| serde_json::from_str::<Value>(encoded).ok());
    let Some(settings) = settings.and_then(|value| value.as_object().cloned()) else {
        return Value::Object(Map::new());
    };
    let mut projected = Map::new();
    for key in [
        "language",
        "model",
        "recall_mode",
        "recall_judge_model",
        "consolidation_model",
        "reasoning_effort",
        "consolidation_reasoning_effort",
    ] {
        if let Some(value) = settings.get(key) {
            projected.insert(key.to_owned(), value.clone());
        }
    }
    Value::Object(projected)
}

fn read_projects(
    database: &Connection,
) -> Result<Vec<AppNewChatBriefingProject>, AppNewChatBriefingReadError> {
    let mut projects = database
        .prepare(
            "SELECT id, display_name, ledger_project_id FROM projects \
             WHERE archived = 0 AND status = 'active' ORDER BY display_name ASC",
        )
        .map_err(AppNewChatBriefingReadError)?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })
        .map_err(AppNewChatBriefingReadError)?
        .map(|row| row.map_err(AppNewChatBriefingReadError))
        .collect::<Result<Vec<_>, _>>()?;

    let mut titles = database
        .prepare(concat!(
            "SELECT title FROM chats c WHERE project_id = ?1 AND archived = 0 AND NOT ",
            untouched_import!(),
            " ORDER BY updated_at DESC, id ASC LIMIT 8"
        ))
        .map_err(AppNewChatBriefingReadError)?;
    let mut output = Vec::with_capacity(projects.len());
    for (id, display_name, ledger_project_id) in projects.drain(..) {
        let recent_session_titles = titles
            .query_map([&id], |row| row.get::<_, String>(0))
            .map_err(AppNewChatBriefingReadError)?
            .map(|row| row.map_err(AppNewChatBriefingReadError))
            .collect::<Result<Vec<_>, _>>()?;
        output.push(AppNewChatBriefingProject {
            id,
            display_name,
            ledger_project_id,
            recent_session_titles: unique_titles(recent_session_titles),
        });
    }
    Ok(output)
}

fn unique_titles(values: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    values
        .into_iter()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty() && seen.insert(value.clone()))
        .take(8)
        .collect()
}
