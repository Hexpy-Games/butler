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

#[cfg(test)]
mod tests {
    use std::{fs, path::PathBuf};

    use rusqlite::Connection;

    use super::read_mcp_graph;

    fn root() -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "butler-mcp-graph-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    // test-category: format-pin
    #[test]
    fn serving_graph_search_uses_read_only_schema() {
        let root = root();
        serving_graph_format(&root);
        fs::remove_dir_all(root).unwrap();
    }
    fn serving_graph_format(root: &std::path::Path) {
        let id = uuid::Uuid::new_v4().to_string();
        let memory = root.join("cognition/memory");
        let generation = memory.join("generations").join(&id);
        fs::create_dir_all(&generation).unwrap();
        fs::write(
            generation.join("manifest.json"),
            include_str!("generation/fixtures/format/empty-manifest.json").replace("<EMPTY>", &id),
        )
        .unwrap();
        fs::write(
            memory.join("active-generation.json"),
            include_str!("generation/fixtures/format/empty-descriptor.json")
                .replace("<EMPTY>", &id),
        )
        .unwrap();
        let path = generation.join("graph.sqlite");
        crate::cognition::graph::GraphRepository::create_fresh(&path, "2026-10-02T00:00:00.000Z")
            .unwrap();
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "INSERT INTO memory_nodes(id,type,label_original,identity_scope,project_id,created_at)
             VALUES ('a','concept','Garden','project','garden','now'),
                    ('b','tool','Watering','project','garden','now'),
                    ('c','tool','Private tool','project','other','now');
             INSERT INTO edges(edge_id,source_node_id,target_node_id,rel_type)
             VALUES ('ab','a','b','uses'),('bc','b','c','uses');
             INSERT INTO memory_chunks(memory_chunk_id,source_key,current_revision,project_id,
               origin_kind,status,source_hash,created_at,updated_at)
             VALUES ('chunk','key','r1','garden','user_input','active','hash','now','now');
             INSERT INTO memory_chunk_sources(source_id,episode_id,revision,source_kind,part_id,
               scalar_pointer,byte_start,byte_end,content_hash,role,origin_kind,observed_at,basis)
             VALUES ('s','chunk','r1','conversation','p','/text',0,6,'hash','user','user_input','now','user_statement');
             INSERT INTO memory_aliases(node_id,surface_original,nfc_key,folded_key,source_id,resolution_kind)
             VALUES ('a','Garden','Garden','garden','s','exact');
             INSERT INTO memory_alias_postings(gram,alias_id) SELECT 'ard',alias_id FROM memory_aliases WHERE node_id='a';"
        ).unwrap();
        drop(db);
        let before = fs::read(&path).unwrap();
        let output = read_mcp_graph(root, "GARD", Some("concept"), Some("garden"), 2).unwrap();
        let value: serde_json::Value = serde_json::from_str(&output).unwrap();
        assert_eq!(
            value["entities"],
            serde_json::json!([
                {"id":"a","type":"concept","name":"Garden","project":"garden","properties":{}},
                {"id":"b","type":"tool","name":"Watering","project":"garden","properties":{},"hops":1}
            ])
        );
        assert_eq!(
            value["relationships"],
            serde_json::json!([
                {"from":"a","to":"b","hops":1}
            ])
        );
        assert_eq!(fs::read(path).unwrap(), before);
        let excluded = read_mcp_graph(root, "garden", Some("person"), None, 2).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&excluded).unwrap()["entities"],
            serde_json::json!([])
        );
    }
}
