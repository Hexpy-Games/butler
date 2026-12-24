//! The prompt snapshots of turns, which quote what memory, rules and the
//! profile said when the turn was prepared.
use std::time::Duration;

use super::{SqlitePurgeRepository, StorageError};

/// A turn stores its documents before it is admitted. After this long, one
/// that was being prepared across the cut is a live row that names them.
const ADMISSION_GRACE: Duration = Duration::from_secs(30);

/// The user and project documents last stored before `?1`.
macro_rules! stale {
    () => {
        "scope_kind IN ('user','project') AND created_at<?1"
    };
}

/// One page of the stale documents no live turn names.
const DELETE_UNUSED: &str = concat!(
    "DELETE FROM btcc_context_documents WHERE rowid IN (\
     SELECT rowid FROM btcc_context_documents WHERE ",
    stale!(),
    " AND context_ref NOT IN (\
     SELECT r.value FROM btcc_turns t, json_each(t.context_json,'$.profileRefs') r \
       WHERE t.semantic_state IN ('admitted','delivery_committed') \
     UNION SELECT r.value FROM btcc_turns t, json_each(t.context_json,'$.recentFeedbackRefs') r \
       WHERE t.semantic_state IN ('admitted','delivery_committed') \
     UNION SELECT r.value FROM btcc_turns t, json_each(t.context_json,'$.mandatoryHotCacheRefs') r \
       WHERE t.semantic_state IN ('admitted','delivery_committed') \
     UNION SELECT r.value FROM btcc_turns t, json_each(t.context_json,'$.optionalHotCacheRefs') r \
       WHERE t.semantic_state IN ('admitted','delivery_committed')) LIMIT 256)"
);

impl SqlitePurgeRepository {
    /// Removes every user and project prompt copy stored before now, except
    /// those a live turn uses. True when such a copy is left.
    pub async fn purge_working_copies(&self) -> Result<bool, StorageError> {
        let cut: String = self
            .storage
            .execute(|db| {
                db.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ','now')", [], |row| {
                    row.get(0)
                })
                .map_err(StorageError::sqlite)
            })
            .await?;
        if !self.stale_copies(cut.clone()).await? {
            return Ok(false);
        }
        tokio::time::sleep(ADMISSION_GRACE).await;
        self.delete_all(DELETE_UNUSED.to_owned(), vec![cut.clone()])
            .await?;
        self.empty_wal().await?;
        self.stale_copies(cut).await
    }

    async fn stale_copies(&self, cut: String) -> Result<bool, StorageError> {
        self.storage
            .execute(move |db| {
                db.query_row(
                    concat!(
                        "SELECT EXISTS(SELECT 1 FROM btcc_context_documents WHERE ",
                        stale!(),
                        ")"
                    ),
                    [cut],
                    |row| row.get(0),
                )
                .map_err(StorageError::sqlite)
            })
            .await
    }
}
