use super::{AppApplication, AppSessionSummary};
use crate::gateway::remote_computers::{self, SessionStateCache, active_state, session_state_path};
use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    path::Path,
};

/// What the computer last reported about its conversations.
async fn cached_state(butler_data: &Path, computer_id: &str) -> Option<SessionStateCache> {
    tokio::fs::read(session_state_path(butler_data, computer_id))
        .await
        .ok()
        .and_then(|bytes| serde_json::from_slice::<SessionStateCache>(&bytes).ok())
        .filter(|loaded| loaded.version == 1)
}

/// The chats of the computer whose cached turn state is an active one; a turn
/// waiting for the user's approval is not running.
pub async fn remote_running_sessions(butler_data: &Path, computer_id: &str) -> HashSet<String> {
    cached_state(butler_data, computer_id)
        .await
        .into_iter()
        .flat_map(|loaded| loaded.sessions)
        .filter(|(_, state)| {
            let turn = state.active_turn_state.as_deref();
            active_state(turn) && turn != Some("waiting_for_form")
        })
        .map(|(chat, _)| chat)
        .collect()
}

impl AppApplication {
    pub(super) async fn load_remote_sessions(&self, sessions: &mut [AppSessionSummary]) {
        if !sessions.iter().any(|session| session.computer_id.is_some()) {
            return;
        }
        let computers = remote_computers::list(&self.butler_data)
            .await
            .unwrap_or_default();
        let names: HashMap<_, _> = computers
            .iter()
            .map(|computer| (computer.id(), computer.name()))
            .collect();
        let mut cache = HashMap::new();
        for session in sessions {
            let Some(computer_id) = session.computer_id.as_deref() else {
                continue;
            };
            let name = names.get(computer_id);
            session.computer_name = name.map(|name| (*name).to_owned());
            let state = if name.is_some() {
                if let Entry::Vacant(entry) = cache.entry(computer_id) {
                    entry.insert(cached_state(&self.butler_data, computer_id).await);
                }
                cache
                    .get(computer_id)
                    .and_then(Option::as_ref)
                    .and_then(|loaded| loaded.sessions.get(&session.id))
            } else {
                None
            };
            session.active_turn_state = state.and_then(|state| state.active_turn_state.clone());
            session.attention_required = state.is_some_and(|state| state.attention_required);
            session.attention_source = session.attention_required.then_some("self");
        }
    }
}
