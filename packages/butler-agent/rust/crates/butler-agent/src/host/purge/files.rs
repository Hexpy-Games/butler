//! Files kept for deleted sessions, each found by an exact key. A missing file
//! is already removed; symbolic links are never followed. The chat's workspace
//! folder and the files made in work folders are not touched.
use std::{
    collections::BTreeSet,
    fs, io,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
};

use butler_gateway::gateway::AppPurgeKeys;
use butler_platform::{data_paths, secure_fs};
use butler_runtime::outputs::OutputStore;
use serde_json::{Map, Value};

const TOOL_OUTPUTS: &str = "artifacts/tool-output";
const EXTERNAL: &str = "external";
const INBOUND_STATES: [&str; 4] = ["pending", "processing", "processed", "failed"];
/// What a settled record can be renamed to; it keeps the message text.
const INBOUND_LEFTOVERS: [&str; 4] = ["interrupted", "deferred", "recovered", "withdrawn"];
/// The one part of a runtime session id that file names spell differently.
const APP_SESSION_PREFIX: &str = "butler/app-";

pub(super) fn remove(data_root: &Path, keys: &AppPurgeKeys) -> io::Result<()> {
    let folders = [
        TOOL_OUTPUTS,
        data_paths::TRANSCRIPTS,
        data_paths::COMPACTIONS,
        EXTERNAL,
        data_paths::INBOUND,
    ]
    .map(|folder| data_root.join(folder));
    butler_memory::cognition::ensure_data_authority(
        data_root,
        &folders.each_ref().map(PathBuf::as_path),
    )
    .map_err(io::Error::other)?;
    tool_outputs(&data_root.join(TOOL_OUTPUTS), &keys.tool_outputs)?;
    let outputs = OutputStore::new(data_root);
    for session in &keys.sessions {
        // Outputs a steward or worker never handed over are filed under its own id.
        outputs.remove_session(session)?;
        transcript(data_root, session)?;
        external_folders(data_root, session)?;
    }
    // Snapshots are filed under the conversation id of a session.
    for id in keys.sessions.iter().chain(&keys.conversations) {
        compaction(data_root, id)?;
    }
    inbound_events(&data_root.join(data_paths::INBOUND), &keys.sessions)
}

fn missing_is_done(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn entries(folder: &Path) -> io::Result<Vec<fs::DirEntry>> {
    match fs::read_dir(folder) {
        Ok(entries) => entries.collect(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

fn is_file(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(metadata.is_file()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// `<date>/<id>.json`, for ids the artifact reader accepts.
fn tool_outputs(root: &Path, ids: &BTreeSet<String>) -> io::Result<()> {
    let names: Vec<String> = ids
        .iter()
        .filter(|id| !id.trim().is_empty() && !id.contains(['/', '\\']))
        .map(|id| format!("{id}.json"))
        .collect();
    if names.is_empty() {
        return Ok(());
    }
    for date in entries(root)? {
        if !date.file_type()?.is_dir() {
            continue;
        }
        for name in &names {
            missing_is_done(fs::remove_file(date.path().join(name)))?;
        }
    }
    Ok(())
}

/// The values of one string field in the lines of a JSON-lines file.
fn line_fields(
    path: &Path,
    field: &'static str,
) -> io::Result<impl Iterator<Item = io::Result<Option<String>>>> {
    let lines = BufReader::new(secure_fs::open_read_no_follow(path)?).split(b'\n');
    Ok(lines.filter_map(move |line| match line {
        Ok(line) => serde_json::from_slice::<Value>(&line)
            .ok()
            .map(|value| Ok(value[field].as_str().map(str::to_owned))),
        Err(error) => Some(Err(error)),
    }))
}

/// Whether the file may be taken as this id's: every line that names an owner
/// names it, and at least one does, unless its file name is unambiguous.
fn owned_by(path: &Path, field: &'static str, id: &str) -> io::Result<bool> {
    let mut named = false;
    let mut other = false;
    for owner in line_fields(path, field)? {
        if let Some(owner) = owner? {
            named |= owner == id;
            other |= owner != id;
        }
    }
    Ok(!other && (named || unambiguous(id)))
}

/// File names are lossy, so the file must say it is this session's. Its tool
/// calls stay, without content, for the usage totals.
fn transcript(data_root: &Path, session: &str) -> io::Result<()> {
    let path = butler_runtime::operations::session_transcript_path(data_root, session);
    if !is_file(&path)? {
        return Ok(());
    }
    if !owned_by(&path, "sessionId", session)? {
        tracing::warn!(session = %session, "A transcript of another owner was left");
        return Ok(());
    }
    let (mut kept, mut reduced) = (false, true);
    for line in lines(&path)? {
        let line = line?;
        match tool_line(&line, session) {
            Some(tool) => {
                kept = true;
                reduced &= tool.as_bytes() == line;
            }
            None => reduced = false,
        }
    }
    if !kept {
        return missing_is_done(fs::remove_file(&path));
    }
    if reduced {
        return Ok(());
    }
    let write = |file: &mut fs::File| {
        for line in lines(&path)? {
            if let Some(tool) = tool_line(&line?, session) {
                writeln!(file, "{tool}")?;
            }
        }
        Ok(())
    };
    secure_fs::replace_private(&path, write, |error| error)
}

fn lines(path: &Path) -> io::Result<impl Iterator<Item = io::Result<Vec<u8>>>> {
    Ok(BufReader::new(secure_fs::open_read_no_follow(path)?).split(b'\n'))
}

/// What the usage totals read of a tool call or result, and nothing else.
fn tool_line(line: &[u8], session: &str) -> Option<String> {
    let event: Value = serde_json::from_slice(line).ok()?;
    let kind = event["kind"]
        .as_str()
        .filter(|kind| matches!(*kind, "tool_call" | "tool_result"))?;
    let name = event["payload"]["name"]
        .as_str()
        .filter(|name| !name.is_empty())?;
    let mut kept = Map::new();
    kept.insert("sessionId".into(), session.into());
    kept.insert("kind".into(), kind.into());
    if let Some(timestamp) = event["timestamp"].as_str() {
        kept.insert("timestamp".into(), timestamp.into());
    }
    let mut payload = Map::new();
    payload.insert("name".into(), name.into());
    if let Some(ok) = event["payload"]["ok"].as_bool() {
        payload.insert("ok".into(), ok.into());
    }
    kept.insert("payload".into(), payload.into());
    Some(Value::Object(kept).to_string())
}

/// Whether no other session id can sanitize to the same file name.
fn unambiguous(id: &str) -> bool {
    let rest = id.strip_prefix(APP_SESSION_PREFIX).unwrap_or(id);
    !rest.is_empty()
        && rest
            .chars()
            .all(|value| value.is_ascii_alphanumeric() || matches!(value, '_' | '-'))
}

/// The snapshot file and its lock. A snapshot goes only when its lines say it is
/// this id's.
fn compaction(data_root: &Path, id: &str) -> io::Result<()> {
    let path = butler_runtime::context::compaction_snapshot_path(data_root, id);
    let mut owned = unambiguous(id);
    if is_file(&path)? {
        owned = owned_by(&path, "session_id", id)?;
        if owned {
            missing_is_done(fs::remove_file(&path))?;
        } else {
            tracing::warn!(session = %id, "A compaction snapshot of another owner was left");
        }
    }
    let lock = path.with_extension("flock");
    if owned && is_file(&lock)? {
        missing_is_done(fs::remove_file(lock))?;
    }
    Ok(())
}

/// Folders of external agents record no owner, so only an unambiguous name goes.
fn external_folders(data_root: &Path, session: &str) -> io::Result<()> {
    if !unambiguous(session) {
        tracing::warn!(session = %session, "External agent folders with a shared name were left");
        return Ok(());
    }
    let name = session.replace('/', "_");
    for agent in ["claude", "agy"] {
        secure_fs::remove_tree(&data_root.join(EXTERNAL).join(agent).join(&name))?;
    }
    Ok(())
}

/// `<id>.json`, or a settled leftover of it.
fn inbound_record(path: &Path) -> bool {
    let Some(extension) = path.extension() else {
        return false;
    };
    extension == "json"
        || INBOUND_LEFTOVERS.iter().any(|left| extension == *left)
            && path
                .file_stem()
                .is_some_and(|stem| Path::new(stem).extension().is_some_and(|e| e == "json"))
}

/// Whether the file is a claim without a finished record of the same name: its
/// event is still being handled.
fn still_handled(root: &Path, state: &str, path: &Path) -> io::Result<bool> {
    let Some(name) = path.file_name() else {
        return Ok(false);
    };
    if state != "processing" || path.extension().is_none_or(|extension| extension != "json") {
        return Ok(false);
    }
    Ok(!is_file(&root.join("processed").join(name))? && !is_file(&root.join("failed").join(name))?)
}

/// Queued and settled inbound events carry the message text. One claimed after
/// the keys were read stays: the second look at the keys sees its claim, and the
/// purge is tried again.
fn inbound_events(root: &Path, sessions: &BTreeSet<String>) -> io::Result<()> {
    // In the order an event moves, so one that moves meanwhile is still seen.
    for state in INBOUND_STATES {
        for entry in entries(&root.join(state))? {
            let path = entry.path();
            if !inbound_record(&path)
                || !entry.file_type()?.is_file()
                || still_handled(root, state, &path)?
            {
                continue;
            }
            let mut bytes = Vec::new();
            let read = secure_fs::open_read_no_follow(&path)
                .and_then(|mut file| file.read_to_end(&mut bytes).map(drop));
            match read {
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                read => read?,
            }
            let Ok(record) = serde_json::from_slice::<Value>(&bytes) else {
                continue;
            };
            let session = record["envelope"]["routingHints"]["sessionId"].as_str();
            if session.is_some_and(|session| sessions.contains(session)) {
                missing_is_done(fs::remove_file(path))?;
            }
        }
    }
    Ok(())
}
