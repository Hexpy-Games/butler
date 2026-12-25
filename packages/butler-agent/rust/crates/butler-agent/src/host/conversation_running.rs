//! Delegated work counts as running in the conversation list, as in the App
//! list, and a conversation on another computer runs as that computer last said.
use std::{
    collections::{HashMap, hash_map::Entry},
    path::Path,
};

use butler_gateway::gateway::remote_running_sessions;
use butler_turn::btcc::{BtccError, SubsessionService};
use serde_json::Value;

pub(crate) async fn mark_delegated_running(
    subsessions: &SubsessionService,
    butler_data: &Path,
    mut listed: Value,
) -> Result<Value, BtccError> {
    let idle = listed["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["running"] == false)
        .filter_map(|row| row["external_session_id"].as_str().map(str::to_owned))
        .collect::<Vec<_>>();
    let running = if idle.is_empty() {
        Vec::new()
    } else {
        subsessions.running_parents(idle).await?
    };
    let mut computers = HashMap::new();
    let rows = listed.get_mut("sessions").and_then(Value::as_array_mut);
    for row in rows.into_iter().flatten() {
        let computer = row["gateway_origin"]
            .as_str()
            .and_then(|origin| origin.strip_prefix("computer:"))
            .map(str::to_owned);
        if let Some(computer) = computer {
            let chats = match computers.entry(computer) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => {
                    let chats = remote_running_sessions(butler_data, entry.key()).await;
                    entry.insert(chats)
                }
            };
            let runs = row["app_session_id"]
                .as_str()
                .is_some_and(|chat| chats.contains(chat));
            row["running"] = Value::Bool(runs);
        } else if row["external_session_id"]
            .as_str()
            .is_some_and(|id| running.iter().any(|parent| parent == id))
        {
            row["running"] = Value::Bool(true);
        }
    }
    Ok(listed)
}
