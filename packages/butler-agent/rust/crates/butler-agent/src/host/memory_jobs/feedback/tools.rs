use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde_json::Value;

use crate::host::HostError;

use super::failure;

const TREE: &str = "WITH RECURSIVE tree(turn_id) AS (
  SELECT ?1
  UNION
  SELECT child.turn_id FROM tree
  JOIN btcc_session_relations r ON r.parent_turn_id = tree.turn_id
  JOIN btcc_turns child ON child.session_id = r.child_session_id
)";

pub(super) struct Call {
    pub call_id: String,
    pub tool: String,
    pub target_kind: Option<String>,
    pub ok: bool,
    pub code: Option<String>,
}

pub(super) fn open(data_root: &Path) -> Result<Option<Connection>, HostError> {
    let path = data_root.join(butler_platform::data_paths::BTCC_DB);
    if !path.try_exists().map_err(failure)? {
        return Ok(None);
    }
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map(Some)
        .map_err(failure)
}

pub(super) fn excluded(db: &Connection, turn: &str) -> Result<bool, HostError> {
    db.query_row(
        "SELECT json_extract(context_json, '$.scheduleRun') IS NOT NULL,
                COALESCE(json_extract(context_json, '$.userRef'), '') = 'steward-role'
         FROM btcc_turns WHERE turn_id = ?1",
        [turn],
        |row| Ok(row.get::<_, bool>(0)? || row.get::<_, bool>(1)?),
    )
    .optional()
    .map(|excluded| excluded.unwrap_or(false))
    .map_err(failure)
}

pub(super) fn calls(db: &Connection, turn: &str) -> Result<Vec<Call>, HostError> {
    let mut stmt = db
        .prepare_cached(&format!(
            "{TREE}
         SELECT c.call_id, c.tool_name, c.arguments_json, c.status,
                COALESCE(c.error_code, json_extract(c.result_json, '$.error.code')),
                COALESCE(json_extract(c.result_json, '$.ok'), 1)
         FROM tree JOIN btcc_guided_tool_calls c ON c.turn_id = tree.turn_id
         ORDER BY c.started_at, c.call_id",
        ))
        .map_err(failure)?;
    stmt.query_map([turn], |row| {
        let arguments: String = row.get(2)?;
        let status: String = row.get(3)?;
        let code: Option<String> = row.get(4)?;
        let ok_flag: i64 = row.get(5)?;
        Ok(Call {
            call_id: row.get(0)?,
            tool: row.get(1)?,
            target_kind: target_kind(&arguments),
            ok: status == "completed" && ok_flag != 0,
            code: code.or_else(|| (status == "cancelled").then(|| "cancelled".into())),
        })
    })
    .map_err(failure)?
    .collect::<Result<Vec<_>, _>>()
    .map_err(failure)
}

pub(super) fn rounds(db: &Connection, turn: &str) -> Result<u64, HostError> {
    db.prepare_cached(&format!(
        "{TREE}
         SELECT COUNT(*) FROM tree JOIN btcc_model_round_acceptances a ON a.turn_id = tree.turn_id",
    ))
    .map_err(failure)?
    .query_row([turn], |row| row.get(0))
    .map_err(failure)
}

fn target_kind(arguments_json: &str) -> Option<String> {
    let args: Value = serde_json::from_str(arguments_json).ok()?;
    if let Some(command) = args["command"].as_str() {
        let token = command.split_whitespace().next()?.trim_matches(['"', '\'']);
        let name = token.rsplit(['/', '\\']).next()?.to_lowercase();
        return (!name.is_empty() && name.chars().count() <= 40).then_some(name);
    }
    if let Some(path) = args["path"]
        .as_str()
        .or_else(|| args["requests"][0]["path"].as_str())
    {
        let name = path.rsplit(['/', '\\']).next()?;
        let (stem, extension) = name.rsplit_once('.')?;
        return (!stem.is_empty()
            && (1..=10).contains(&extension.len())
            && extension.bytes().all(|byte| byte.is_ascii_alphanumeric()))
        .then(|| extension.to_ascii_lowercase());
    }
    args["steps"][0]["action"].as_str().map(str::to_owned)
}
