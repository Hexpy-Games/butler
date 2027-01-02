//! Durable execution and result delivery journal on the existing BTCC SQLite lane.
//! Each command completes synchronously on that lane; no record cache is retained.

mod contracts;
mod delivery;
mod earlier_steps;
pub use earlier_steps::earlier_steps_sql;
mod read;
mod read_sources;
mod requested;
pub(in crate::btcc::storage) use requested::{AskedBy, asked_by, note_read};
mod write;

use std::sync::Arc;

use rusqlite::OptionalExtension;

use super::{BtccStorage, StorageError, StorageResult};
pub use contracts::{
    ToolJournalCall, ToolJournalCloseoutRow, ToolJournalFinish, ToolJournalFinishStatus,
    ToolJournalRecord, ToolJournalSignature, ToolJournalStart,
};

/// The guided tool-call journal.
pub struct ToolJournalRepository {
    storage: BtccStorage,
    clock: Arc<dyn Fn() -> String + Send + Sync>,
}

impl ToolJournalRepository {
    /// A journal over the store and clock.
    pub fn new(storage: BtccStorage, clock: Arc<dyn Fn() -> String + Send + Sync>) -> Self {
        Self { storage, clock }
    }

    /// Journals a started call.
    pub async fn start(&self, input: ToolJournalStart) -> StorageResult<()> {
        let clock = self.clock.clone();
        self.storage
            .execute(move |db| write::start(db, &input, &*clock))
            .await
    }

    /// Mark an approved call as dispatched before the external effect starts.
    pub async fn dispatching(&self, turn_id: String, call_id: String) -> StorageResult<()> {
        self.storage.execute(move |db| {
            db.execute("UPDATE btcc_guided_tool_calls SET status='started' WHERE turn_id=?1 AND call_id=?2 AND status IN ('started','awaiting_authority')", rusqlite::params![turn_id,call_id]).map_err(crate::btcc::storage::StorageError::sqlite)?;
            Ok(())
        }).await
    }

    /// Journals a call's result.
    pub async fn finish(&self, input: ToolJournalFinish) -> StorageResult<()> {
        let clock = self.clock.clone();
        self.storage
            .execute(move |db| write::finish(db, input, &*clock))
            .await
    }

    /// A turn's journaled call.
    pub async fn find_for_turn(
        &self,
        turn_id: String,
        call_id: String,
    ) -> StorageResult<Option<ToolJournalRecord>> {
        self.storage
            .execute(move |db| read::find(db, &turn_id, &call_id))
            .await
    }

    /// The turn's restart requests.
    pub async fn restart_requests(&self, turn_id: String) -> StorageResult<Vec<ToolJournalRecord>> {
        self.storage
            .execute(move |db| read::restart_requests(db, &turn_id))
            .await
    }

    /// The durable note and whether another turn's marked text needs a flag.
    pub async fn stored_text_marks(&self, turn: String) -> StorageResult<(bool, bool)> {
        self.storage.stored_text_marks(turn).await
    }

    /// Whether the turn's work was asked for by the user.
    pub async fn requested_by_user(&self, turn: String) -> StorageResult<bool> {
        self.storage
            .read(move |db| requested::requested_by_user(db, &turn))
            .await
    }

    pub async fn started_by_user(&self, turn: String) -> StorageResult<bool> {
        self.storage
            .read(move |db| requested::started_by_user(db, &turn))
            .await
    }
}

impl BtccStorage {
    /// The note and reader side of the text test for the named turn.
    pub async fn stored_text_marks(&self, turn: String) -> StorageResult<(bool, bool)> {
        use rusqlite::OptionalExtension;
        self.read(move |db| {
            let test = butler_canon::store::outside_text_test_sql("1", "viewer");
            db.query_row(
                &format!(
                    "SELECT COALESCE(json_extract(context_json,'$.readOutside'),0)=1, {test}
                         FROM btcc_turns viewer WHERE turn_id=?1"
                ),
                [turn],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map(|marks| marks.unwrap_or((false, true)))
            .map_err(super::StorageError::sqlite)
        })
        .await
    }
}

impl ToolJournalRepository {
    /// Prompt continuity needs only the newest source-visible calls. Result
    /// bodies are hydrated for this one projection and released before model I/O.
    pub async fn recent_for_prompt(
        &self,
        turn_id: String,
    ) -> StorageResult<Vec<ToolJournalRecord>> {
        self.storage
            .execute(move |db| read::recent_for_prompt(db, &turn_id))
            .await
    }

    /// The total and bounded newest-first prompt lines from earlier turns of this Work.
    pub async fn earlier_steps_for_prompt(
        &self,
        turn: String,
        session: String,
        budget: usize,
    ) -> StorageResult<(usize, Vec<String>)> {
        self.storage
            .execute(move |db| earlier_steps::read(db, &turn, &session, budget))
            .await
    }

    /// A page of the turn's calls for closeout.
    pub async fn closeout_page(
        &self,
        turn_id: String,
        after_rowid: i64,
        limit: usize,
    ) -> StorageResult<Vec<ToolJournalCloseoutRow>> {
        self.storage
            .execute(move |db| read::closeout_page(db, &turn_id, after_rowid, limit))
            .await
    }

    /// Each of the turn's calls: the tool it ran, its status and its refusal code.
    pub async fn turn_calls(&self, turn_id: String) -> StorageResult<Vec<ToolJournalCall>> {
        self.storage
            .execute(move |db| read::turn_calls(db, &turn_id))
            .await
    }

    /// Whether the turn's final text carries either outside mark.
    pub async fn outside_text(&self, turn_id: String) -> StorageResult<Option<bool>> {
        let outside = butler_canon::store::outside_text_sql("t");
        self.storage
            .read(move |db| {
                db.query_row(
                    &format!("SELECT {outside} FROM btcc_turns t WHERE t.turn_id=?1"),
                    [turn_id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(StorageError::sqlite)
            })
            .await
    }

    /// Signatures of the turn's calls, for resume.
    pub async fn list_signatures(
        &self,
        turn_id: String,
    ) -> StorageResult<Vec<ToolJournalSignature>> {
        self.storage
            .execute(move |db| read::list_signatures(db, &turn_id))
            .await
    }

    /// Marks a call of the turn as bringing in outside content.
    pub async fn mark_external(&self, turn_id: String, call_id: String) -> StorageResult<()> {
        self.storage
            .execute(move |db| write::mark_external(db, &turn_id, &call_id))
            .await
    }

    /// Each of the turn's finished calls: its tool, whether it brought in outside
    /// content, and whether that was text an outside turn left.
    pub async fn completed_marks(
        &self,
        turn_id: String,
    ) -> StorageResult<Vec<(String, bool, bool)>> {
        self.storage
            .execute(move |db| read::completed_marks(db, &turn_id))
            .await
    }

    /// Work backfill consumes identities, never prior result bodies or arguments.
    pub async fn completed_call_identities(
        &self,
        turn_id: String,
    ) -> StorageResult<Vec<(String, String)>> {
        self.storage
            .execute(move |db| read::completed_call_identities(db, &turn_id))
            .await
    }

    pub(crate) async fn admit_delivery(
        &self,
        turn_id: String,
        call_id: String,
    ) -> StorageResult<()> {
        self.storage
            .execute(move |db| delivery::admit(db, &turn_id, &call_id))
            .await
    }

    pub(crate) async fn begin_delivery(
        &self,
        turn_id: String,
        call_id: String,
        round_id: String,
    ) -> StorageResult<()> {
        self.storage
            .execute(move |db| delivery::begin(db, &turn_id, &call_id, &round_id))
            .await
    }

    pub(crate) async fn release_deliveries(
        &self,
        turn_id: String,
        round_id: String,
    ) -> StorageResult<()> {
        self.storage
            .execute(move |db| delivery::release(db, &turn_id, &round_id))
            .await
    }

    pub(crate) async fn acknowledge_deliveries(
        &self,
        turn_id: String,
        round_id: String,
        response_sha256: String,
    ) -> StorageResult<()> {
        self.storage
            .execute(move |db| delivery::acknowledge(db, &turn_id, &round_id, &response_sha256))
            .await
    }

    pub(crate) async fn promote_acknowledged(
        &self,
        turn_id: String,
        call_id: String,
    ) -> StorageResult<()> {
        self.storage
            .execute(move |db| delivery::promote(db, &turn_id, &call_id))
            .await
    }
}
