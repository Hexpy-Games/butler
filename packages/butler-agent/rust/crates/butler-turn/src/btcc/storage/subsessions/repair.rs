//! Open relations the Settings conversation repair may close, read in one snapshot.
use super::terminal::subtree;
use super::*;
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};

/// An open relation that still owes a result, with every turn and session of
/// its subtree.
pub(crate) struct ChildRepairCandidate {
    pub parent_session_id: String,
    pub child_session_id: String,
    /// The child turn whose result is owed.
    pub turn_id: String,
    /// A relation in its subtree, itself included, waits to dispatch its owed
    /// turn: created or waiting for a free slot, with no turn row yet.
    pub dispatch_window: bool,
    pub subtree_sessions: Vec<String>,
    pub subtree_turns: Vec<String>,
}

/// The repair's relation read, taken before its live-work read.
pub struct ChildRepairCandidates {
    pub(crate) candidates: Vec<ChildRepairCandidate>,
    /// Child session to parent session of every open relation.
    pub(crate) open_parents: HashMap<String, String>,
}

/// Every open relation, with its owed turn's inputs and whether it owes a result.
const OPEN_SQL: &str = concat!(
    "WITH open(parent,child,latest,direction,pending,owes) AS (
       SELECT r.parent_session_id,r.child_session_id,
         COALESCE((SELECT t.turn_id FROM btcc_turns t WHERE t.session_id=r.child_session_id ORDER BY t.rowid DESC LIMIT 1),d.child_turn_id),
         (SELECT i.instruction_id FROM btcc_subsession_directions i WHERE i.relation_id=r.relation_id AND i.status='pending' ORDER BY i.revision LIMIT 1),
         COALESCE(d.dispatch_state,'')='pending',
         ",
    RELATION_OWES_RESULT_SQL!(),
    "
       FROM btcc_session_relations r JOIN btcc_subsession_delegations d ON d.relation_id=r.relation_id
       WHERE r.activity_terminal=0)
     SELECT parent,child,latest,direction,pending,owes,
       EXISTS(SELECT 1 FROM btcc_steward_results x WHERE x.child_session_id=open.child AND x.child_turn_id=open.latest)
     FROM open"
);

const SESSION_TURNS_SQL: &str = "SELECT turn_id FROM btcc_turns WHERE session_id=?1
    UNION SELECT d.child_turn_id FROM btcc_session_relations r
    JOIN btcc_subsession_delegations d ON d.relation_id=r.relation_id WHERE r.child_session_id=?1";

struct OpenRelation {
    parent: String,
    child: String,
    turn: String,
    owes: bool,
}

impl SqliteSubsessionRepository {
    pub(crate) async fn child_repair_candidates(
        &self,
    ) -> Result<ChildRepairCandidates, StorageError> {
        self.storage.read(read_candidates).await
    }
}

/// Open relations, and the child sessions whose owed turn waits to dispatch.
fn open_relations(db: &Connection) -> Result<(Vec<OpenRelation>, HashSet<String>), StorageError> {
    let rows = db
        .prepare(OPEN_SQL)
        .map_err(StorageError::sqlite)?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, bool>(4)?,
                row.get::<_, bool>(5)?,
                row.get::<_, bool>(6)?,
            ))
        })
        .map_err(StorageError::sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(StorageError::sqlite)?;
    let (mut open, mut waiting) = (Vec::with_capacity(rows.len()), HashSet::new());
    for (parent, child, latest, direction, pending, owes, answered) in rows {
        // A pending direction owes its own turn's result once the latest one is saved.
        let turn = match direction.filter(|_| answered) {
            Some(instruction) => direction_turn_id(&instruction),
            None => latest,
        };
        if pending && !turn_exists(db, &turn)? {
            waiting.insert(child.clone());
        }
        open.push(OpenRelation {
            parent,
            child,
            turn,
            owes,
        });
    }
    Ok((open, waiting))
}

fn turn_exists(db: &Connection, turn: &str) -> Result<bool, StorageError> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM btcc_turns WHERE turn_id=?1)",
        [turn],
        |row| row.get(0),
    )
    .map_err(StorageError::sqlite)
}

fn read_candidates(db: &Connection) -> Result<ChildRepairCandidates, StorageError> {
    let (open, waiting) = open_relations(db)?;
    let mut candidates = Vec::new();
    for relation in open.iter().filter(|relation| relation.owes) {
        let subtree_sessions = subtree(db, &relation.child)?;
        let mut subtree_turns = vec![relation.turn.clone()];
        for session in &subtree_sessions {
            subtree_turns.extend(
                db.prepare_cached(SESSION_TURNS_SQL)
                    .map_err(StorageError::sqlite)?
                    .query_map([session], |row| row.get::<_, String>(0))
                    .map_err(StorageError::sqlite)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(StorageError::sqlite)?,
            );
        }
        candidates.push(ChildRepairCandidate {
            parent_session_id: relation.parent.clone(),
            child_session_id: relation.child.clone(),
            turn_id: relation.turn.clone(),
            dispatch_window: subtree_sessions
                .iter()
                .any(|session| waiting.contains(session)),
            subtree_sessions,
            subtree_turns,
        });
    }
    let open_parents = open
        .into_iter()
        .map(|relation| (relation.child, relation.parent))
        .collect();
    Ok(ChildRepairCandidates {
        candidates,
        open_parents,
    })
}
