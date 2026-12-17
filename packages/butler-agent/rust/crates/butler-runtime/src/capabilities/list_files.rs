//! Source-compatible bounded workspace file discovery.

mod cursor;

use std::time::Instant;

use serde_json::{Value, json};

use super::{CapabilityError, CapabilityInvocation, evidence};
use butler_turn::workspace::{
    ListStop, WorkspaceFiles, WorkspaceListInput, WorkspaceListLimits, WorkspaceListOutcome,
};

pub(super) fn definition() -> Value {
    json!({
        "type":"function", "name":"list_files",
        "description":"Discover regular files under an absolute or workspace-relative directory with deterministic bounded results; empty subdirectories are listed in empty_dirs. Use root and include_globs/exclude_globs to narrow discovery, then read a candidate with read_file.",
        "parameters":{"type":"object","additionalProperties":false,"properties":{
            "root":{"type":"string","description":"Absolute or workspace-relative directory to inspect. Defaults to the active workspace root."},
            "include_globs":{"type":"array","items":{"type":"string"},"description":"Optional workspace-relative file globs applied during traversal."},
            "exclude_globs":{"type":"array","items":{"type":"string"},"description":"Optional workspace-relative file or directory globs excluded during traversal."},
            "max_results":{"type":"integer","minimum":1,"maximum":1000},
            "max_files":{"type":"integer","minimum":1,"maximum":50000},
            "max_dirs":{"type":"integer","minimum":1,"maximum":10000},
            "max_depth":{"type":"integer","minimum":0,"maximum":100},
            "timeout_ms":{"type":"integer","minimum":10,"maximum":30000},
            "cursor":{"type":"string"}
        }},
        "effectBoundary":"none", "concurrencySafe":true,
        "interruptBehavior":"continue", "transcriptVisibility":"visible"
    })
}

pub(super) async fn execute(
    workspace: &WorkspaceFiles,
    input: CapabilityInvocation<'_>,
) -> Result<Value, CapabilityError> {
    let started = Instant::now();
    let args = match super::arguments::parse(input.call) {
        Ok(args) => args,
        Err((code, detail)) => {
            return Ok(json!({"ok":false,"error":code,"detail":detail,
                "message":"Tool arguments must be a JSON object.",
                "recovery_hint":"Retry list_files with root, include_globs, exclude_globs, max_results, or cursor fields.",
                "evidence_capability_receipts":evidence::list_limitation(code)}));
        }
    };
    let workspace_root = super::arguments::root(&input, &args)?
        .to_string_lossy()
        .into_owned();
    let root = normalize_root(args.get("root"));
    let include = match globs(&args, "include_globs", "include") {
        Ok(value) => value,
        Err((message, hint)) => return Ok(invalid_arguments(&message, &hint)),
    };
    let exclude = match globs(&args, "exclude_globs", "exclude") {
        Ok(value) => value,
        Err((message, hint)) => return Ok(invalid_arguments(&message, &hint)),
    };
    let limits = WorkspaceListLimits {
        max_results: integer(args.get("max_results"), 100, 1, 1_000)?,
        max_files: integer(args.get("max_files"), 5_000, 1, 50_000)?,
        max_dirs: integer(args.get("max_dirs"), 1_000, 1, 10_000)?,
        max_depth: integer(args.get("max_depth"), 25, 0, 100)?,
        elapsed_ms: integer(args.get("timeout_ms"), 5_000, 10, 30_000)? as u64,
    };
    let query = request_query(&workspace_root, &root, &include, &exclude, limits)?;
    let cursor_input = args.get("cursor").filter(|value| {
        !value
            .as_str()
            .is_some_and(|text| butler_core::public_text::trim_js_whitespace(text).is_empty())
    });
    let position = cursor_input.and_then(cursor::decode);
    if cursor_input.is_some() && position.as_ref().is_none_or(|cursor| cursor.query != query) {
        return Ok(invalid_cursor(
            u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        ));
    }
    let (admitted_root, requested_root) = butler_turn::workspace::contained_target(
        std::path::Path::new(&workspace_root),
        &root,
        input.allowed_folders,
    );
    let outcome = workspace
        .list_files(WorkspaceListInput {
            root: admitted_root.to_path_buf(),
            requested_root,
            path_form: super::arguments::path_form(&input),
            protected: super::arguments::walk_protection(&input),
            include_globs: include.clone(),
            exclude_globs: exclude.clone(),
            after_path: position.map(|cursor| cursor.marker),
            include_after_path: false,
            limits,
        })
        .await
        .map_err(|error| CapabilityError::caused(error.code(), error))?
        .map_err(|source| CapabilityError::caused("workspace_list_io_error", source))?;
    match outcome {
        WorkspaceListOutcome::Rejected(rejection) => {
            let error = if matches!(
                rejection.reason,
                "directory_not_allowed" | "not_a_directory"
            ) {
                "not_a_directory"
            } else {
                rejection.reason
            };
            let mut result = json!({
                "ok":false, "error":error, "guard":rejection.guard,
                "message":rejection.guard["message"].as_str().unwrap_or("The requested directory could not be accessed."),
                "recovery_hint":"Choose a directory the OS account can access.",
                "evidence_capability_receipts":evidence::list_limitation(error)
            });
            if let Some(path) = rejection.safe_path {
                result["path"] = json!(path);
            }
            Ok(result)
        }
        WorkspaceListOutcome::Listed(listed) => {
            let files: Vec<Value> = listed
                .files
                .into_iter()
                .map(|file| json!({"path":file.path,"bytes":file.bytes}))
                .collect();
            let truncated = listed.stopped_by.is_some();
            let marker = listed
                .last_file_path
                .as_deref()
                .or(listed.last_path.as_deref())
                .or_else(|| files.last().and_then(|file| file["path"].as_str()));
            let next_cursor = if truncated
                && matches!(
                    listed.stopped_by,
                    None | Some(ListStop::MaxResults | ListStop::MaxFiles)
                ) {
                marker.map(|path| cursor::encode(&query, path))
            } else {
                None
            };
            let mut references = json!({"root":listed.root,"include_globs":include,
                "exclude_globs":exclude,"files_considered":listed.files_considered,
                "dirs_visited":listed.dirs_visited,"io_errors":listed.io_errors,
                "truncated":truncated});
            if let Some(reason) = listed.stopped_by {
                references["stopped_by"] = json!(reason.as_str());
            }
            let mut result = json!({
                "ok":true, "root":listed.root, "files":files,
                "empty_dirs":listed.empty_dirs,
                "files_considered":listed.files_considered,
                "dirs_visited":listed.dirs_visited, "io_errors":listed.io_errors,
                "truncated":truncated,
                "metrics":{"elapsed_ms":listed.elapsed_ms.max(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)),
                    "files_considered":listed.files_considered,
                    "files_returned":files.len(),
                    "dirs_visited":listed.dirs_visited,
                    "io_errors":listed.io_errors},
                "evidence_receipts":evidence::list_execution(
                    files.len(), next_cursor.is_some(), truncated,
                    &references),
                "evidence_capability_receipts":evidence::list_capability(
                    &files, listed.files_considered, listed.dirs_visited, truncated)
            });
            if let Some(reason) = listed.stopped_by {
                result["stopped_by"] = json!(reason.as_str());
                if !matches!(reason, ListStop::MaxResults | ListStop::MaxFiles) {
                    result["recovery_hint"] = json!(if reason == ListStop::IoError {
                        "Discovery hit a workspace I/O error; retry list_files with a narrower admitted root or glob."
                    } else {
                        "Discovery stopped before a safe file boundary; narrow the root/globs or raise the directory/depth/time cap and retry without cursor."
                    });
                }
            }
            if let Some(cursor) = next_cursor {
                result["next_cursor"] = json!(cursor);
            }
            Ok(result)
        }
    }
}

pub(super) fn normalize_root(value: Option<&Value>) -> String {
    let Some(text) = value.and_then(Value::as_str) else {
        return ".".into();
    };
    let text = butler_core::public_text::trim_js_whitespace(text);
    if text.is_empty() {
        return ".".into();
    }
    butler_platform::tool_paths::discovery_root(text)
}

pub(super) fn globs(
    args: &serde_json::Map<String, Value>,
    canonical: &str,
    legacy: &str,
) -> Result<Vec<String>, (String, String)> {
    let canonical_present = args.contains_key(canonical);
    let legacy_present = args.contains_key(legacy);
    let canonical_value = normalize_globs(args.get(canonical), canonical)?;
    let legacy_value = normalize_globs(args.get(legacy), legacy)?;
    if canonical_present && legacy_present && canonical_value != legacy_value {
        return Err((
            format!("{canonical} and replay alias {legacy} disagree after normalization."),
            format!("Provide only {canonical} with one canonical glob list."),
        ));
    }
    Ok(if canonical_present {
        canonical_value
    } else {
        legacy_value
    })
}

fn normalize_globs(value: Option<&Value>, name: &str) -> Result<Vec<String>, (String, String)> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let values = value
        .as_array()
        .filter(|values| values.iter().all(Value::is_string))
        .ok_or_else(|| {
            (
                format!("{name} must be an array of strings when supplied."),
                format!(
                    "Provide {name} as an array containing only workspace-relative glob strings."
                ),
            )
        })?;
    let mut normalized: Vec<String> = values
        .iter()
        .filter_map(Value::as_str)
        .map(|text| {
            let text = butler_core::public_text::trim_js_whitespace(text).replace('\\', "/");
            text.strip_prefix("./").unwrap_or(&text).to_owned()
        })
        .filter(|text| !text.is_empty())
        .collect();
    normalized.sort_by(|left, right| left.encode_utf16().cmp(right.encode_utf16()));
    normalized.dedup();
    Ok(normalized)
}

pub(super) fn integer(
    value: Option<&Value>,
    fallback: usize,
    min: usize,
    max: usize,
) -> Result<usize, CapabilityError> {
    let Some(value) = value else {
        return Ok(fallback);
    };
    let number = butler_core::json::coerce_number(value)
        .map_err(|source| CapabilityError::caused("invalid_number_conversion", source))?;
    Ok(if number.is_finite() {
        butler_core::json::saturating_usize(number.floor().max(min as f64).min(max as f64))
    } else {
        fallback
    })
}

fn invalid_arguments(message: &str, recovery_hint: &str) -> Value {
    json!({"ok":false,"error":"invalid_arguments","message":message,
        "recovery_hint":recovery_hint,
        "evidence_capability_receipts":evidence::list_limitation("invalid_arguments")})
}

fn invalid_cursor(elapsed_ms: u64) -> Value {
    json!({"ok":false,"error":"invalid_cursor",
        "message":"The list_files cursor is malformed or does not match the current discovery options.",
        "recovery_hint":"Restart list_files without cursor using the same root and glob filters.",
        "metrics":{"elapsed_ms":elapsed_ms},
        "evidence_capability_receipts":evidence::list_limitation("invalid_cursor")})
}

fn request_query(
    workspace_root: &str,
    root: &str,
    include: &[String],
    exclude: &[String],
    limits: WorkspaceListLimits,
) -> Result<String, CapabilityError> {
    super::cursor::query_hash(&json!({
        "workspace_root":workspace_root, "root":root,
        "include_globs":include, "exclude_globs":exclude,
        "limits":{"maxResults":limits.max_results,"maxFiles":limits.max_files,
            "maxDirs":limits.max_dirs,"maxDepth":limits.max_depth,
            "elapsedMs":limits.elapsed_ms}
    }))
    .map_err(|source| CapabilityError::caused("cursor_query_json_failed", source))
}
