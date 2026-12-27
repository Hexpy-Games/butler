//! The prompt snapshots of turns, which quote what memory, rules and the
//! profile said when the turn was prepared.
use std::time::Duration;

use rusqlite::params;

use super::super::context_documents::{NAMED_REFS, WITHOUT_PROMPT};
use super::{SqlitePurgeRepository, StorageError, json};

/// A turn stores its documents before it is admitted. After this long, one
/// that was being prepared across the cut is a live row that names them.
const ADMISSION_GRACE: Duration = Duration::from_secs(30);

/// The user and project documents last stored before `?1`.
macro_rules! stale {
    () => {
        "scope_kind IN ('user','project') AND created_at<?1"
    };
}

/// One page of the stale documents no running turn names.
const DELETE_UNUSED: &str = concat!(
    "DELETE FROM btcc_context_documents WHERE rowid IN (\
     SELECT rowid FROM btcc_context_documents WHERE ",
    stale!(),
    " AND context_ref NOT IN (\
     SELECT r.value FROM btcc_turns t, json_each(t.context_json,'$.profileRefs') r \
       WHERE t.turn_id IN (SELECT value FROM json_each(?2)) \
     UNION SELECT r.value FROM btcc_turns t, json_each(t.context_json,'$.recentFeedbackRefs') r \
       WHERE t.turn_id IN (SELECT value FROM json_each(?2)) \
     UNION SELECT r.value FROM btcc_turns t, json_each(t.context_json,'$.mandatoryHotCacheRefs') r \
       WHERE t.turn_id IN (SELECT value FROM json_each(?2)) \
     UNION SELECT r.value FROM btcc_turns t, json_each(t.context_json,'$.optionalHotCacheRefs') r \
       WHERE t.turn_id IN (SELECT value FROM json_each(?2))) LIMIT 256)"
);

/// The turns whose stored continuation still holds a prompt that is not to be
/// kept: every delivered turn, and any other whose documents are stale or gone.
fn kept_prompts() -> String {
    format!(
        "SELECT t.rowid FROM btcc_turns t WHERE (CASE \
         WHEN t.authority_continuation_json IS NULL THEN 0 \
         WHEN t.semantic_state='delivered' THEN 1 \
         WHEN NOT json_valid(t.authority_continuation_json) THEN 0 \
         ELSE coalesce(json_extract(t.authority_continuation_json,'$.messages[0].content'),'')<>'' \
           AND EXISTS(SELECT 1 FROM ({NAMED_REFS}) named WHERE NOT EXISTS(\
             SELECT 1 FROM btcc_context_documents d WHERE d.context_ref=named.value \
             AND (d.scope_kind='session' OR d.created_at>=?1))) END)"
    )
}

impl SqlitePurgeRepository {
    /// Removes every user and project prompt copy stored before `cut`, except
    /// those a running turn uses; the prompt inside a stored continuation is
    /// such a copy too. True when such a copy is left.
    pub async fn purge_working_copies(
        &self,
        cut: String,
        active: impl Fn() -> Vec<String> + Clone + Send + 'static,
    ) -> Result<bool, StorageError> {
        if !self.stale_copies(cut.clone()).await? {
            return Ok(false);
        }
        tokio::time::sleep(ADMISSION_GRACE).await;
        // First: which prompts go is read from the documents.
        self.sweep(
            format!(
                "UPDATE btcc_turns SET authority_continuation_json=CASE semantic_state \
                 WHEN 'delivered' THEN NULL ELSE {WITHOUT_PROMPT} END WHERE rowid IN ({} \
                 AND t.turn_id NOT IN (SELECT value FROM json_each(?2)) LIMIT 64)",
                kept_prompts()
            ),
            &cut,
            &active,
        )
        .await?;
        self.sweep(DELETE_UNUSED.to_owned(), &cut, &active).await?;
        self.empty_wal().await?;
        self.stale_copies(cut).await
    }

    /// Repeats a bounded statement until it finds nothing. Each round reads the
    /// running turns on the writer lane: a turn that starts later finds its
    /// documents gone and renews them.
    async fn sweep(
        &self,
        sql: String,
        cut: &str,
        active: &(impl Fn() -> Vec<String> + Clone + Send + 'static),
    ) -> Result<(), StorageError> {
        loop {
            let (sql, cut, active) = (sql.clone(), cut.to_owned(), active.clone());
            let changed = self
                .transaction(move |tx| {
                    tx.execute(&sql, params![cut, json(&active())?])
                        .map_err(StorageError::sqlite)
                })
                .await?;
            if changed == 0 {
                return Ok(());
            }
        }
    }

    async fn stale_copies(&self, cut: String) -> Result<bool, StorageError> {
        self.storage
            .execute(move |db| {
                db.query_row(
                    &format!(
                        concat!(
                            "SELECT EXISTS(SELECT 1 FROM btcc_context_documents WHERE ",
                            stale!(),
                            ") OR EXISTS({})"
                        ),
                        kept_prompts()
                    ),
                    [cut],
                    |row| row.get(0),
                )
                .map_err(StorageError::sqlite)
            })
            .await
    }
}
