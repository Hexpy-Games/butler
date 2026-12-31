//! Compact index loading, source scan, and source-shaped stale refresh.

mod freshness;
mod records;
mod validation;

use std::fs;
use std::io::Write;
use std::path::Path;

use serde_json::{Value, json};

use crate::project_ledger::events::{self, Event};
use crate::project_ledger::{committed, replacing};
use butler_core::locale::LocaleCollation;
use butler_platform::secure_fs;

use super::{CliFailure, CommandContext, io_failure, ledger_id, now_iso};

const INDEX_PATH: &str = "index/project.json";

pub(super) fn status(
    context: &CommandContext,
    collation: &LocaleCollation,
) -> Result<Value, CliFailure> {
    let index = load(&context.root, collation)?;
    Ok(json!({
        "project":index.get("project"),
        "index":index.get("index"),
        "counts":index.get("counts"),
        "issueCount":index.get("issues").and_then(Value::as_array).map(Vec::len).unwrap_or(0),
        "staleViews":crate::project_ledger::commands::query::select(&index,"stale-view",&json!({}),collation)?,
        "nextActions":crate::project_ledger::commands::query::select(&index,"next-actions",&json!({}),collation)?
            .as_array().map(|rows| rows.iter().take(5).cloned().collect::<Vec<_>>()).unwrap_or_default(),
    }))
}

pub(super) fn write(
    context: &CommandContext,
    _collation: &LocaleCollation,
) -> Result<Value, CliFailure> {
    super::with_mutation_claim(&context.root, || write_unlocked(&context.root))
}

pub(super) fn refresh_after_mutation(root: &Path, record: Value) -> Value {
    let mut result = record;
    let derived = match write_unlocked(root) {
        Ok(index) => json!({
            "index_refresh":{
                "ok":true,
                "records":index.pointer("/counts/records"),
                "issues":index.get("issues").and_then(Value::as_array).map(Vec::len),
                "path":index.pointer("/index/path"),
                "generatedAt":index.pointer("/index/generatedAt"),
            },
            "warnings":[],
        }),
        Err(_) => json!({
            "index_refresh":{"ok":false,"error":"index_refresh_failed"},
            "warnings":[{
                "code":"derived_index_refresh_failed",
                "message":"Source mutation succeeded but Project Ledger compact index refresh failed. Run `project-ledger index --project PATH` or Butler native `project_ledger_index` before relying on derived views.",
                "next":[
                    {"command":"project-ledger index --project PATH","reason":"Rebuild the compact Project Ledger index from source records."},
                    {"tool":"project_ledger_index","args":{"project_path":"PATH"},"reason":"Use Butler native Project Ledger index refresh when operating through native tools."}
                ]
            }],
        }),
    };
    crate::project_ledger::work_json::set_field(&mut result, "derived", derived);
    result
}

pub(super) fn load(root: &Path, collation: &LocaleCollation) -> Result<Value, CliFailure> {
    if !committed::publication_version(root)
        .map_err(|source| io_failure().with_source(source))?
        .is_empty()
    {
        return build(root);
    }
    let observed = read_index(root);
    if let Ok(Some(index)) = observed
        && index.pointer("/index/stale").and_then(Value::as_bool) == Some(false)
    {
        return Ok(index);
    }
    let context = CommandContext {
        root: root.to_path_buf(),
    };
    write(&context, collation).or_else(|_| build(root))
}

/// The caller already holds the source mutation claim (render --write).
pub(super) fn load_locked(root: &Path) -> Result<Value, CliFailure> {
    if !committed::publication_version(root)
        .map_err(|source| io_failure().with_source(source))?
        .is_empty()
    {
        return build(root);
    }
    if let Ok(Some(index)) = read_index(root)
        && index.pointer("/index/stale").and_then(Value::as_bool) == Some(false)
    {
        return Ok(index);
    }
    write_unlocked(root).or_else(|_| build(root))
}

pub(super) fn read_index(root: &Path) -> Result<Option<Value>, CliFailure> {
    if !committed::publication_version(root)
        .map_err(|source| io_failure().with_source(source))?
        .is_empty()
    {
        return build(root).map(Some);
    }
    let path = root.join(INDEX_PATH);
    if !path.exists() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&path).map_err(|source| io_failure().with_source(source))?;
    let mut index: Value = serde_json::from_str(&raw).map_err(|source| {
        CliFailure::new("invalid_json", "Invalid Project Ledger index JSON").with_source(source)
    })?;
    let ledger_id = ledger_id(root);
    let source_mtime = freshness::source_max_mtime(root)?;
    let mut metadata = freshness::index(root, &ledger_id, source_mtime)?;
    if index.pointer("/index/path") != metadata.get("path") {
        crate::project_ledger::work_json::set_field(&mut metadata, "stale", json!(true));
    }
    crate::project_ledger::work_json::set_field(
        &mut index,
        "views",
        freshness::views(root, &ledger_id, source_mtime)?,
    );
    crate::project_ledger::work_json::set_field(&mut index, "index", metadata);
    Ok(Some(index))
}

pub(super) fn build(root: &Path) -> Result<Value, CliFailure> {
    let records = records::read(root)?;
    let counts = records::count(&records.projected);
    let projected = records
        .projected
        .into_iter()
        .map(|mut record| {
            if let Some(object) = record.as_object_mut() {
                object.shift_remove("sourceMtimeMs");
            }
            record
        })
        .collect::<Vec<_>>();
    Ok(json!({
        "schema":"project-ledger.index.v1",
        "generatedAt":now_iso()?,
        "project":records.project,
        "counts":counts,
        "records":projected,
        "issues":records.issues,
        "views":freshness::views(root,&records.ledger_id,records.max_mtime_ms)?,
        "index":freshness::index(root,&records.ledger_id,records.max_mtime_ms)?,
        "privacy":{"rawTextIncluded":false,"secretsIncluded":false},
    }))
}

pub(super) fn write_unlocked(root: &Path) -> Result<Value, CliFailure> {
    let mut index = build(root)?;
    let path = root.join(INDEX_PATH);
    fs::create_dir_all(path.parent().ok_or_else(io_failure)?)
        .map_err(|source| io_failure().with_source(source))?;
    let metadata = json!({
        "available":true,"stale":false,"generatedAt":now_iso()?,
        "path":index.pointer("/index/path"),
    });
    crate::project_ledger::work_json::set_field(&mut index, "index", metadata);
    let mut bytes =
        serde_json::to_vec_pretty(&index).map_err(|source| io_failure().with_source(source))?;
    bytes.push(b'\n');
    let event = Event::IndexWritten {
        r#type: "index_written",
        records: index.pointer("/counts/records"),
        issues: index.get("issues").and_then(Value::as_array).map(Vec::len),
    };
    let mut event = events::line(&now_iso()?, event)
        .map_err(|source| io_failure().with_source(source))?
        .into_bytes();
    event.push(b'\n');
    let next = path.with_extension("json.next");
    fs::write(&next, bytes).map_err(|source| io_failure().with_source(source))?;
    {
        let _replace = replacing::replace();
        secure_fs::rename(&next, &path).map_err(|source| io_failure().with_source(source))?;
        fs::OpenOptions::new()
            .append(true)
            .open(root.join("ledger.jsonl"))
            .and_then(|mut file| file.write_all(&event))
            .map_err(|source| io_failure().with_source(source))?;
    }
    read_index(root)?.ok_or_else(io_failure)
}
