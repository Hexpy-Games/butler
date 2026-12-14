//! Routing hints of queue records, read for the Settings conversation repair.

use std::{collections::HashSet, path::Path};

use serde::Deserialize;

use super::io::{file_names, read};
use crate::gateway::inbound_queue::QueueResult;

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
