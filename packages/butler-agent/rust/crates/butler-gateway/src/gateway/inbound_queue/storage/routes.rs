//! Routing hints of queue records, read for the Settings conversation repair
//! and the purge of deleted conversations.

use std::{
    collections::{BTreeSet, HashSet},
    fs,
    path::{Path, PathBuf},
};

use serde::Deserialize;

use super::{
    finished,
    io::{file_names, io_error, read},
    record_path,
};
use crate::gateway::inbound_queue::{QueueResult, QueuedInboundEvent};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Routing {
    routing_hints: Option<Hints>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hints {
    turn_id: Option<String>,
    session_id: Option<String>,
}

/// The file and routing hints of every record in `state`; unparsable records
/// are skipped.
fn hints(root: &Path, state: &str) -> QueueResult<Vec<(PathBuf, Hints)>> {
    let dir = root.join(state);
    let mut all = Vec::new();
    for name in file_names(&dir)? {
        let path = dir.join(name);
        let Some(record) = read(&path)? else {
            continue;
        };
        if let Ok(Routing {
            routing_hints: Some(hints),
        }) = record.envelope.read::<Routing>()
        {
            all.push((path, hints));
        }
    }
    Ok(all)
}

#[derive(Deserialize)]
struct Controlled {
    control: Option<Control>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Control {
    kind: Option<String>,
    turn_id: Option<String>,
}

/// The turn a `cancel_turn` record stops.
fn stop_turn(record: &QueuedInboundEvent) -> Option<String> {
    let control = record.envelope.read::<Controlled>().ok()?.control?;
    if control.kind.as_deref() != Some("cancel_turn") {
        return None;
    }
    control.turn_id
}

/// The turn of a stop still waiting to be claimed. A republished stop that was
/// already claimed cuts nothing.
pub(in crate::gateway::inbound_queue) fn queued_stop(
    root: &Path,
    record: &QueuedInboundEvent,
) -> Option<String> {
    stop_turn(record).filter(|_| record_path(root, "pending", &record.queue_id).exists())
}

/// Turns of the stops in pending (deferred included) and processing records.
pub(in crate::gateway::inbound_queue) fn queued_stops(root: &Path) -> QueueResult<HashSet<String>> {
    let mut turns = HashSet::new();
    for state in ["pending", "processing"] {
        let dir = root.join(state);
        for name in file_names(&dir)? {
            let Some(record) = read(&dir.join(name))? else {
                continue;
            };
            turns.extend(stop_turn(&record));
        }
    }
    Ok(turns)
}

/// Turns and sessions of pending (deferred and parked included) and processing records.
pub(in crate::gateway::inbound_queue) fn live(
    root: &Path,
) -> QueueResult<(HashSet<String>, HashSet<String>)> {
    let (mut turns, mut sessions) = (HashSet::new(), HashSet::new());
    for state in ["pending", "processing"] {
        for (_, hints) in hints(root, state)? {
            turns.extend(hints.turn_id);
            sessions.extend(hints.session_id);
        }
    }
    Ok((turns, sessions))
}

/// The candidates that have a processed or failed record.
pub(in crate::gateway::inbound_queue) fn settled(
    root: &Path,
    candidates: &HashSet<String>,
) -> QueueResult<HashSet<String>> {
    let mut settled = HashSet::new();
    if candidates.is_empty() {
        return Ok(settled);
    }
    for state in ["processed", "failed"] {
        for (_, hints) in hints(root, state)? {
            settled.extend(hints.turn_id.filter(|turn| candidates.contains(turn)));
        }
    }
    Ok(settled)
}

/// Removes the pending records of `sessions`; true while a processing record of
/// them is left whose record is not finished. A crash between writing the
/// finished record and removing the claim leaves such a claim.
pub(in crate::gateway::inbound_queue) fn withdraw_sessions(
    root: &Path,
    sessions: &BTreeSet<String>,
) -> QueueResult<bool> {
    let of_them = |hints: &Hints| {
        hints
            .session_id
            .as_ref()
            .is_some_and(|session| sessions.contains(session))
    };
    for (path, hints) in hints(root, "pending")? {
        if of_them(&hints) {
            match fs::remove_file(path) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                    return Err(io_error(error));
                }
                _ => {}
            }
        }
    }
    let claimed = hints(root, "processing")?;
    Ok(claimed.iter().any(|(path, hints)| {
        let id = path.file_stem().and_then(|stem| stem.to_str());
        of_them(hints) && !id.is_some_and(|id| finished(root, id))
    }))
}
