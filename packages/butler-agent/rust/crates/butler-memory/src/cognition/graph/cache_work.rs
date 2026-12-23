//! Deferred, interruptible cache-job index and read-only work detection.
use super::{GraphRepository, db_error};
use crate::cognition::{CognitionCode, CognitionError, CognitionResult};
use rusqlite::OptionalExtension;
use tokio_util::sync::CancellationToken;

pub(super) const INDEX_SQL: &str = "CREATE INDEX IF NOT EXISTS idx_jobs_hot_cache ON memory_projection_jobs(json_extract(hot_cache_state,'$.state'),last_served_at IS NOT NULL,last_served_at,created_at,job_id) WHERE json_valid(hot_cache_state)";
pub(super) const CLAIM_SQL: &str = r"SELECT j.job_id,j.episode_id,j.revision,j.generation,c.summary,c.summary_status,c.project_id,
                    c.conversation_session_id,COALESCE(c.conversation_start,c.created_at),c.source_key,c.source_hash,
                    j.extraction_version,COALESCE((SELECT s.source_kind FROM memory_chunk_sources s WHERE s.episode_id=j.episode_id AND s.revision=j.revision ORDER BY s.source_id LIMIT 1),''),j.hot_cache_attempt_count,(c.current_revision=j.revision AND c.status='active')
             FROM memory_projection_jobs j JOIN memory_chunks c ON c.memory_chunk_id=j.episode_id 
             WHERE json_valid(j.hot_cache_state) AND json_extract(j.hot_cache_state,'$.state')='pending' AND (c.current_revision!=j.revision OR c.status!='active' OR c.summary_status='complete'
                    OR json_extract(j.semantic_graph_state,'$.state') IN ('complete','failed')
                    OR (json_extract(j.semantic_graph_state,'$.state')='partial' AND COALESCE(json_extract(j.semantic_graph_state,'$.pending_units'),0)=0))
                    AND (j.hot_cache_next_attempt_at IS NULL OR j.hot_cache_next_attempt_at<=?1)
             ORDER BY j.last_served_at IS NOT NULL,j.last_served_at,j.created_at,j.job_id LIMIT 1";
const RECOVERY_SQL: &str = "SELECT 1 FROM memory_projection_jobs WHERE json_valid(hot_cache_state) AND json_extract(hot_cache_state,'$.state')='running' UNION ALL SELECT 1 FROM memory_episode_fts_pending UNION ALL SELECT 1 FROM memory_state WHERE key='episode_fts_script_cursor' LIMIT 1";

impl GraphRepository {
    pub(in crate::cognition) fn cache_index_ready(&self) -> CognitionResult<bool> {
        self.connection()?
            .query_row(
                "SELECT 1 FROM sqlite_schema WHERE name='idx_jobs_hot_cache' AND EXISTS(SELECT 1 FROM memory_state WHERE key='episode_fts_script_seeded') AND EXISTS(SELECT 1 FROM memory_state WHERE key='episode_fts_trigger_version' AND value='2') AND EXISTS(SELECT 1 FROM sqlite_schema WHERE type='trigger' AND name='memory_source_text_stats_insert')",
                [],
                |_| Ok(()),
            )
            .optional()
            .map(|value| value.is_some())
            .map_err(db_error)
    }

    /// Called only by the background cache stage under the consolidation lease.
    pub(in crate::cognition) fn ensure_cache_index(
        &self,
        stop: &CancellationToken,
    ) -> CognitionResult<()> {
        if stop.is_cancelled() {
            return Err(CognitionError::new(
                CognitionCode::MemoryOperationAborted,
                "memory_operation_aborted",
            ));
        }
        if self.cache_index_ready()? {
            return Ok(());
        }
        let db = self.connection()?;
        let watcher = interrupt_on_stop(db.get_interrupt_handle(), stop);
        let cancellation = stop.clone();
        db.progress_handler(1000, Some(move || cancellation.is_cancelled()));
        let result = (|| {
            let tx = db.unchecked_transaction().map_err(db_error)?;
            tx.execute_batch(INDEX_SQL).map_err(db_error)?;
            super::episode_fts::install(&tx)?;
            super::source_stats::install(&tx)?;
            tx.commit().map_err(db_error)
        })();
        if let Some(watcher) = watcher {
            watcher.abort();
        }
        db.progress_handler(0, None::<fn() -> bool>);
        if stop.is_cancelled() {
            return Err(CognitionError::new(
                CognitionCode::MemoryOperationAborted,
                "memory_operation_aborted",
            ));
        }
        result
    }

    /// Missing index requests one background build, never an unindexed poll.
    pub(in crate::cognition) fn has_cache_work(&self, now: &str) -> CognitionResult<bool> {
        if !self.cache_index_ready()? {
            return Ok(true);
        }
        let db = self.connection()?;
        if db
            .query_row(RECOVERY_SQL, [], |_| Ok(()))
            .optional()
            .map_err(db_error)?
            .is_some()
        {
            return Ok(true);
        }
        db.query_row(CLAIM_SQL, [now], |_| Ok(()))
            .optional()
            .map(|value| value.is_some())
            .map_err(db_error)
    }
}

/// Interrupt also reaches SQLite sorting work between VM progress callbacks.
/// This observer owns no writer or file work, and is aborted when creation ends.
pub(super) fn interrupt_on_stop(
    handle: rusqlite::InterruptHandle,
    stop: &CancellationToken,
) -> Option<tokio::task::JoinHandle<()>> {
    let runtime = tokio::runtime::Handle::try_current().ok()?;
    let stop = stop.clone();
    Some(runtime.spawn(async move {
        stop.cancelled().await;
        handle.interrupt();
    }))
}
