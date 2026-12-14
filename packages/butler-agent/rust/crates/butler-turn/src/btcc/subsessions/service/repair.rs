//! Settings › 대화 오류 수정: closes delegations nothing can move forward.
//! It only records results; it never starts, resumes or delivers work.
use super::*;
use crate::btcc::storage::{ChildRepairCandidate, ChildRepairCandidates};
use std::collections::{HashMap, HashSet};

const INTERRUPTED: &str = "child_turn_interrupted";
const ORPHANED: &str = "Closed: its conversation was archived or deleted.";

/// What the runtime still holds that will move work forward.
#[derive(Clone, Debug, Default)]
pub struct ChildLiveWork {
    pub turns: HashSet<String>,
    pub sessions: HashSet<String>,
}

/// Relations the repair closed, counted only when a result was newly saved.
#[derive(Clone, Copy, Debug, Default)]
pub struct ChildRepair {
    pub failed: u64,
    pub cancelled: u64,
}

impl SubsessionService {
    /// The repair's relation read; take the live-work read after it.
    pub async fn child_repair_candidates(&self) -> Result<ChildRepairCandidates, BtccError> {
        self.repository
            .child_repair_candidates()
            .await
            .map_err(BtccError::from)
    }

    /// Closes each topmost orphaned (`cancelled`) or dead (`failed`) relation;
    /// its close covers its subtree. One failure never stops the rest.
    pub async fn repair_children(
        &self,
        read: ChildRepairCandidates,
        live: &ChildLiveWork,
        open_sessions: &HashSet<String>,
    ) -> Result<ChildRepair, BtccError> {
        let mut repair = ChildRepair::default();
        for (candidate, orphan) in closing(&read, live, open_sessions) {
            let (session, turn) = (&candidate.child_session_id, &candidate.turn_id);
            let Ok(false) = self.saved(session, turn).await else {
                continue;
            };
            let (status, summary, code) = if orphan {
                ("cancelled", ORPHANED.to_owned(), None)
            } else {
                (
                    "failed",
                    super::lifecycle::failure_summary(INTERRUPTED),
                    Some(INTERRUPTED.to_owned()),
                )
            };
            if let Err(error) = self
                .complete_child_result(session, turn, status, summary, code, true)
                .await
            {
                butler_core::diagnostic!(
                    "[native-btcc] conversation repair left a child open code={}",
                    error.code()
                );
            }
            if let Ok(true) = self.saved(session, turn).await {
                if orphan {
                    repair.cancelled += 1;
                } else {
                    repair.failed += 1;
                }
            }
        }
        Ok(repair)
    }

    async fn saved(&self, session: &str, turn: &str) -> Result<bool, BtccError> {
        self.repository
            .has_turn_result(session.into(), turn.into())
            .await
            .map_err(|error| {
                butler_core::diagnostic!(
                    "[native-btcc] conversation repair result unread code={}",
                    error.code()
                );
                BtccError::from(error)
            })
    }

    /// The parent's project Work still settles; it writes only Work state.
    pub(super) async fn settle_recorded_result(
        &self,
        session: &str,
        turn: &str,
    ) -> Result<(), BtccError> {
        let result = crate::btcc::storage::subsession_result_id(session, turn);
        if let Some(input) = self
            .repository
            .recorded_parent_input(result)
            .await
            .map_err(BtccError::from)?
        {
            self.settle_parent_result(&input).await?;
        }
        Ok(())
    }
}

/// Topmost dead relations to close, with whether each one is orphaned.
fn closing<'a>(
    read: &'a ChildRepairCandidates,
    live: &ChildLiveWork,
    open_sessions: &HashSet<String>,
) -> Vec<(&'a ChildRepairCandidate, bool)> {
    let closed: HashMap<&str, bool> = read
        .candidates
        .iter()
        .filter(|candidate| dead(candidate, live))
        .map(|candidate| {
            // An orphan still running finishes; its result to an archived chat starts nothing.
            let orphan = !reaches_open(&candidate.parent_session_id, read, open_sessions);
            (candidate.child_session_id.as_str(), orphan)
        })
        .collect();
    read.candidates
        .iter()
        .filter_map(|candidate| {
            let orphan = *closed.get(candidate.child_session_id.as_str())?;
            (!below(&candidate.parent_session_id, read, &closed)).then_some((candidate, orphan))
        })
        .collect()
}

/// A parent is reachable when it is an open conversation, or the child of an
/// open relation whose own parent is reachable.
fn reaches_open(parent: &str, read: &ChildRepairCandidates, open: &HashSet<String>) -> bool {
    let mut session = parent;
    for _ in 0..=read.open_parents.len() {
        if open.contains(session) {
            return true;
        }
        let Some(next) = read.open_parents.get(session) else {
            return false;
        };
        session = next;
    }
    false
}

/// Whether a relation above `parent` is closing too, so its close covers this one.
fn below(parent: &str, read: &ChildRepairCandidates, closed: &HashMap<&str, bool>) -> bool {
    let mut session = parent;
    for _ in 0..=read.open_parents.len() {
        if closed.contains_key(session) {
            return true;
        }
        let Some(next) = read.open_parents.get(session) else {
            return false;
        };
        session = next;
    }
    false
}

/// Nothing in its subtree is live and it is past the create→enqueue window.
fn dead(candidate: &ChildRepairCandidate, live: &ChildLiveWork) -> bool {
    !candidate.dispatch_window
        && !candidate
            .subtree_turns
            .iter()
            .any(|turn| live.turns.contains(turn))
        && !candidate
            .subtree_sessions
            .iter()
            .any(|session| live.sessions.contains(session))
}
