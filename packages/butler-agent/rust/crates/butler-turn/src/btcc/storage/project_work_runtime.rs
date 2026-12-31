//! Project Work's SQLite observation runtime on the existing BTCC actor.

mod delegated_result;
mod legacy;
pub(in crate::btcc) mod material;
mod projection;
mod result;

use std::sync::Arc;

use rusqlite::{Connection, TransactionBehavior, params};

use crate::btcc::work::{
    LegacyProjectWorkSource, ProjectWorkCapturedMaterial, ProjectWorkCommittedResultInput,
    ProjectWorkDispositionPreparation, ProjectWorkLegacyInput, ProjectWorkLegacyObservation,
    ProjectWorkLegacyObserveInput, ProjectWorkLegacyRuntime, ProjectWorkLegacySnapshot,
    ProjectWorkLocateInput, ProjectWorkMaterialInput, ProjectWorkObserveWorks,
    ProjectWorkOperationIdentity, ProjectWorkResultRuntime, ProjectWorkRuntimeProjection,
    ProjectWorkToolResultEvidence,
};
use crate::btcc::work::{OriginalRequest, WorkResultFact, WorkTurnScope, WorkView};
use crate::btcc::{BtccError, PortFuture};

use super::work::{STEWARD_OWNED_WORKS_SQL, may_close};
use super::{BtccStorage, StorageError, StorageResult};

pub(crate) use delegated_result::ledger_summary;

/// The SQLite project Work runtime: projection, results and legacy import.
#[derive(Clone)]
pub struct SqliteProjectWorkRuntime {
    storage: BtccStorage,
    clock: Arc<dyn Fn() -> String + Send + Sync>,
    raw_r2_source: Arc<dyn LegacyProjectWorkSource>,
}

impl SqliteProjectWorkRuntime {
    /// A runtime over the store, clock and legacy R2 source.
    pub fn new(
        storage: BtccStorage,
        clock: Arc<dyn Fn() -> String + Send + Sync>,
        raw_r2_source: Arc<dyn LegacyProjectWorkSource>,
    ) -> Self {
        Self {
            storage,
            clock,
            raw_r2_source,
        }
    }

    async fn read<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&Connection) -> StorageResult<T> + Send + 'static,
    ) -> Result<T, BtccError> {
        self.storage
            .execute(move |db| operation(db))
            .await
            .map_err(BtccError::from)
    }

    async fn write<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&Connection, &dyn Fn() -> String) -> StorageResult<T> + Send + 'static,
    ) -> Result<T, BtccError> {
        let clock = self.clock.clone();
        self.storage
            .execute(move |db| {
                let transaction = db
                    .transaction_with_behavior(TransactionBehavior::Immediate)
                    .map_err(StorageError::sqlite)?;
                let value = operation(&transaction, &*clock)?;
                transaction.commit().map_err(StorageError::sqlite)?;
                Ok(value)
            })
            .await
            .map_err(BtccError::from)
    }
}

impl ProjectWorkRuntimeProjection for SqliteProjectWorkRuntime {
    fn locate_canonical_works(
        &self,
        input: ProjectWorkLocateInput,
    ) -> PortFuture<'_, crate::btcc::work::ProjectWorkCanonicalLocation> {
        Box::pin(async move { self.read(move |db| projection::locate(db, &input)).await })
    }
    fn load_original_request(&self, scope: WorkTurnScope) -> PortFuture<'_, OriginalRequest> {
        Box::pin(async move {
            self.read(move |db| projection::original_request(db, &scope))
                .await
        })
    }
    fn load_result_facts(&self, work_id: String) -> PortFuture<'_, Vec<WorkResultFact>> {
        Box::pin(async move {
            self.read(move |db| projection::result_facts(db, &work_id))
                .await
        })
    }
    fn closable_open_works(&self, input: ProjectWorkLocateInput) -> PortFuture<'_, Vec<String>> {
        Box::pin(async move {
            self.read(move |db| {
                let mut statement = db
                    .prepare(&format!(
                        "SELECT w.work_id FROM btcc_guided_works w
                         WHERE w.session_id=?1 AND w.status IN ('open','blocked')
                         AND w.scope_kind='project' AND w.scope_ref=?2 AND w.ledger_project_id=?3
                         AND w.canonical_head_sha256 IS NOT NULL
                         AND w.work_id NOT IN (
                             SELECT json_extract(d.packet_json,'$.parent_work_ref.work_id')
                             {STEWARD_OWNED_WORKS_SQL}
                             AND json_extract(d.packet_json,'$.parent_work_ref.work_id') IS NOT NULL
                         )"
                    ))
                    .map_err(StorageError::sqlite)?;
                let works = statement
                    .query_map(
                        params![
                            input.session_id,
                            input.scope.app_project_id,
                            input.scope.ledger_project_id
                        ],
                        |row| row.get::<_, String>(0),
                    )
                    .map_err(StorageError::sqlite)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(StorageError::sqlite)?;
                let Some(turn) = input.turn_id else {
                    return Ok(works);
                };
                let mut closable = Vec::new();
                for work in works {
                    if may_close(db, &turn, &work)? {
                        closable.push(work);
                    }
                }
                Ok(closable)
            })
            .await
        })
    }
    fn operation_recorded_at(
        &self,
        identity: ProjectWorkOperationIdentity,
    ) -> PortFuture<'_, String> {
        Box::pin(async move {
            let stored = self
                .read(move |db| projection::operation_recorded_at(db, &identity))
                .await?;
            Ok(stored.unwrap_or_else(|| (self.clock)()))
        })
    }
    fn prepare_disposition(
        &self,
        command: crate::btcc::work::DispositionCommand,
        current: WorkView,
    ) -> PortFuture<'_, ProjectWorkDispositionPreparation> {
        Box::pin(async move {
            self.read(move |db| projection::prepare_disposition(db, &command, &current))
                .await
        })
    }
    fn capture_work_material(
        &self,
        input: ProjectWorkMaterialInput,
    ) -> PortFuture<'_, ProjectWorkCapturedMaterial> {
        Box::pin(async move { self.read(move |db| material::capture(db, &input)).await })
    }
    fn observe_canonical_works(&self, input: ProjectWorkObserveWorks) -> PortFuture<'_, ()> {
        Box::pin(async move {
            self.write(move |db, clock| result::observe_works(db, &input, clock))
                .await
        })
    }
}

impl ProjectWorkResultRuntime for SqliteProjectWorkRuntime {
    fn read_committed_result(
        &self,
        input: ProjectWorkCommittedResultInput,
    ) -> PortFuture<'_, ProjectWorkToolResultEvidence> {
        Box::pin(async move {
            self.read(move |db| result::read_committed(db, &input))
                .await
        })
    }
}

impl ProjectWorkLegacyRuntime for SqliteProjectWorkRuntime {
    fn read_import_observation(
        &self,
        input: ProjectWorkLegacyInput,
    ) -> PortFuture<'_, Option<ProjectWorkLegacyObservation>> {
        Box::pin(async move {
            self.read(move |db| legacy::import_observation(db, &input))
                .await
        })
    }
    fn capture_stable_snapshot(
        &self,
        input: ProjectWorkLegacyInput,
    ) -> PortFuture<'_, Option<Arc<ProjectWorkLegacySnapshot>>> {
        Box::pin(async move {
            let current = self
                .write({
                    let input = input.clone();
                    move |db, _| legacy::capture_sqlite(db, &input)
                })
                .await?;
            if let Some(current) = current {
                return Ok(Some(Arc::new(current)));
            }
            Ok(legacy::capture_raw_r2(self, &input).await?.map(Arc::new))
        })
    }
    fn revalidate_before_observation(
        &self,
        input: ProjectWorkLegacyInput,
        snapshot: Arc<ProjectWorkLegacySnapshot>,
    ) -> PortFuture<'_, ()> {
        Box::pin(async move { legacy::revalidate(self, input, snapshot).await })
    }
    fn observe_imported(&self, input: ProjectWorkLegacyObserveInput) -> PortFuture<'_, ()> {
        Box::pin(async move {
            self.write(move |db, clock| legacy::observe_imported(db, &input, clock))
                .await
        })
    }
}
