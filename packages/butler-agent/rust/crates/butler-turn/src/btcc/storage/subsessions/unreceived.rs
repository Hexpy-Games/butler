use super::{SqliteSubsessionRepository, StoredSubsessionDelegation};
use crate::btcc::ChildRole;
use crate::btcc::storage::StorageError;
use rusqlite::OptionalExtension;

impl SqliteSubsessionRepository {
    /// A Steward continues only the Work its relation follows or its pending
    /// direction's new Work; with both gone it has nothing left to continue.
    pub(crate) async fn steward_closed(
        &self,
        relation: &StoredSubsessionDelegation,
    ) -> Result<bool, StorageError> {
        Ok(relation.packet.child_role == ChildRole::Steward
            && self
                .open_relation_by_work(relation.root_work_id.clone())
                .await?
                .is_none()
            && !self
                .has_pending_direction(relation.relation_id.clone())
                .await?)
    }

    /// Whether a result can still start a turn of this session.
    pub async fn awaits_result(&self, session: String) -> Result<bool, StorageError> {
        if !self.has_active_child(session.clone()).await? {
            return Ok(false);
        }
        match self.by_child(session).await? {
            Some(relation) => Ok(!self.steward_closed(&relation).await?),
            None => Ok(true),
        }
    }
}

/// The Steward-queue turn that receives a Worker result (`result_delivery.rs`).
pub(crate) fn worker_result_turn_id(result_id: &str) -> String {
    format!(
        "worker-result-turn-{}",
        crate::btcc::digest_identity(result_id)
    )
}

/// The message a Worker result is admitted from in its Steward queue (`result_delivery.rs`).
pub(crate) fn worker_result_message_id(result_id: &str) -> String {
    format!("worker-result-message:{result_id}")
}

/// A Worker result its open Steward has not yet received in a turn.
pub(super) fn has_unreceived_worker_result(
    db: &rusqlite::Connection,
    parent: &str,
) -> Result<bool, StorageError> {
    let mut statement = db
        .prepare_cached(
            "SELECT o.result_id FROM btcc_subsession_outbox o
             JOIN btcc_session_relations r ON r.relation_id=o.relation_id
             JOIN btcc_subsession_delegations d ON d.relation_id=r.relation_id
             JOIN btcc_session_relations sr ON sr.child_session_id=r.parent_session_id
             JOIN btcc_subsession_delegations sd ON sd.relation_id=sr.relation_id
             WHERE r.parent_session_id=?1 AND json_extract(o.input_json,'$.route')='steward_queue'
               AND json_extract(o.input_json,'$.record_only') IS NOT 1
               AND json_extract(d.packet_json,'$.superseded_by') IS NULL
               AND (EXISTS (SELECT 1 FROM btcc_guided_works w WHERE w.work_id=sd.root_work_id AND w.status IN ('open','blocked'))
                    OR EXISTS (SELECT 1 FROM btcc_subsession_directions i WHERE i.relation_id=sr.relation_id AND i.status='pending'))",
        )
        .map_err(StorageError::sqlite)?;
    let results = statement
        .query_map([parent], |row| row.get::<_, String>(0))
        .map_err(StorageError::sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(StorageError::sqlite)?;
    for result in results {
        let turn = worker_result_turn_id(&result);
        let started = db
            .query_row("SELECT 1 FROM btcc_turns WHERE turn_id=?1", [&turn], |_| {
                Ok(())
            })
            .optional()
            .map_err(StorageError::sqlite)?
            .is_some();
        if !started {
            return Ok(true);
        }
    }
    Ok(false)
}
