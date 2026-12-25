//! Routing hints of queue records, read for the Settings conversation repair.

use std::{collections::HashSet, path::Path};

use serde::Deserialize;

use super::{
    io::{file_names, read},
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

/// Routing hints of every record in `state`; unparsable records are skipped.
fn hints(root: &Path, state: &str) -> QueueResult<Vec<Hints>> {
    let dir = root.join(state);
    let mut all = Vec::new();
    for name in file_names(&dir)? {
        let Some(record) = read(&dir.join(name))? else {
            continue;
        };
        if let Ok(Routing {
            routing_hints: Some(hints),
        }) = record.envelope.read::<Routing>()
        {
            all.push(hints);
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
        for hints in hints(root, state)? {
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
        for hints in hints(root, state)? {
            settled.extend(hints.turn_id.filter(|turn| candidates.contains(turn)));
        }
    }
    Ok(settled)
}
