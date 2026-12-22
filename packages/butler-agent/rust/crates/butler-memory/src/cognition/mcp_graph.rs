//! Read-only adapter for the MCP graph tool over the serving graph.

mod serving;

use crate::cognition::{CognitionPathEnvironment, active_memory_descriptor_exists};

use std::path::Path;

use serde_json::{Map, Value, json};

#[derive(Debug)]
struct Entity {
    id: String,
    entity_type: String,
    name: String,
    project: Option<String>,
    properties: String,
    hops: Option<u32>,
}

/// Failures reading the serving graph for the MCP graph tool.
/// `Display` is the text returned to the tool caller.
#[derive(Debug, thiserror::Error)]
pub enum McpGraphReadError {
    /// The active-generation descriptor could not be read or parsed.
    #[error("memory_generation_unavailable: {0}")]
    GenerationUnavailable(#[source] Box<dyn std::error::Error + Send + Sync>),
    /// The serving graph database could not be queried.
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    /// A stored entity or the response could not be encoded or decoded.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

/// Answers the MCP query from the active generation; an empty result while
/// none is published. This read-only adapter grants no writer authority.
pub fn read_mcp_graph(
    data_root: &Path,
    query: &str,
    entity_type: Option<&str>,
    project: Option<&str>,
    max_hops: u32,
) -> Result<String, McpGraphReadError> {
    let paths = CognitionPathEnvironment::default();
    if !active_memory_descriptor_exists(data_root, &paths)
        .map_err(|error| McpGraphReadError::GenerationUnavailable(error.into()))?
    {
        return Ok(json!({"entities": [], "relationships": []}).to_string());
    }
    serving::read(data_root, &paths, query, entity_type, project, max_hops)
}

fn entity_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Entity> {
    Ok(Entity {
        id: row.get(0)?,
        entity_type: row.get(1)?,
        name: row.get(2)?,
        project: row.get(3)?,
        properties: row.get(4)?,
        hops: None,
    })
}

fn entity_value(entity: &Entity) -> Result<Value, McpGraphReadError> {
    let properties: Value = if entity.properties.is_empty() {
        json!({})
    } else {
        serde_json::from_str(&entity.properties)?
    };
    let mut value = Map::new();
    value.insert("id".into(), Value::String(entity.id.clone()));
    value.insert("type".into(), Value::String(entity.entity_type.clone()));
    value.insert("name".into(), Value::String(entity.name.clone()));
    value.insert(
        "project".into(),
        entity
            .project
            .clone()
            .map(Value::String)
            .unwrap_or(Value::Null),
    );
    value.insert("properties".into(), properties);
    if let Some(hops) = entity.hops {
        value.insert("hops".into(), Value::Number(hops.into()));
    }
    Ok(Value::Object(value))
}
