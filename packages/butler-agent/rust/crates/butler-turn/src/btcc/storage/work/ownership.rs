//! Whose Work it is, from the turns that worked on it.

use rusqlite::Connection;

use crate::btcc::BtccError;
use crate::btcc::storage::tool_journal::{AskedBy, asked_by};

use super::{BtccStorage, StorageError, StorageResult, common, read};

fn users(db: &Connection, work_id: &str) -> StorageResult<bool> {
    let mut statement = db
        .prepare(
            "SELECT DISTINCT turn_id FROM btcc_guided_turn_work_bindings
             INDEXED BY idx_btcc_guided_turn_work_history WHERE work_id=?1",
        )
        .map_err(StorageError::sqlite)?;
    let turns = statement
        .query_map([work_id], |row| row.get::<_, String>(0))
        .map_err(StorageError::sqlite)?;
    let mut found = false;
    for turn in turns {
        let turn = turn.map_err(StorageError::sqlite)?;
        if !matches!(asked_by(db, &turn), Ok(AskedBy::Butler)) {
            return Ok(true);
        }
        found = true;
    }
    Ok(!found)
}

/// A turn Butler started never closes Work the user asked for.
pub(in crate::btcc::storage) fn may_close(
    db: &Connection,
    turn_id: &str,
    work_id: &str,
) -> StorageResult<bool> {
    Ok(asked_by(db, turn_id)? == AskedBy::User || !users(db, work_id)?)
}

impl BtccStorage {
    /// Whether opening Work would displace open Work the user asked for.
    pub async fn users_work_open(&self, session: String, turn: String) -> Result<bool, BtccError> {
        self.read(move |db| {
            if common::bound(db, &turn)?.is_some() {
                return Ok(false);
            }
            let mut statement = db
                .prepare(
                    "SELECT work_id FROM btcc_guided_works
                     WHERE session_id=?1 AND status IN ('open','blocked')",
                )
                .map_err(StorageError::sqlite)?;
            let works = statement
                .query_map([session], |row| row.get::<_, String>(0))
                .map_err(StorageError::sqlite)?;
            for work in works {
                if !may_close(db, &turn, &work.map_err(StorageError::sqlite)?)? {
                    return Ok(true);
                }
            }
            Ok(false)
        })
        .await
        .map_err(BtccError::from)
    }

    /// Whether the turn would record Work that only Butler has worked on.
    pub async fn records_own_work(
        &self,
        session: String,
        turn: String,
        named: Option<String>,
    ) -> Result<bool, BtccError> {
        self.read(move |db| {
            if asked_by(db, &turn)? != AskedBy::Butler {
                return Ok(false);
            }
            let target = match common::bound(db, &turn)? {
                Some(bound) => Some(bound),
                None => common::head(db, &session)?.filter(common::WorkRow::is_open),
            };
            match target {
                Some(work) => Ok(named.is_none_or(|id| id == work.id) && !users(db, &work.id)?),
                None => Ok(named.is_none()),
            }
        })
        .await
        .map_err(BtccError::from)
    }

    /// Whether the Work holds outside text for this viewer.
    pub async fn work_holds_outside(
        &self,
        viewer: String,
        work: String,
    ) -> Result<bool, BtccError> {
        self.read(move |db| {
            if common::work(db, &work)?.is_none() {
                return Ok(work.starts_with("guided-work-"));
            }
            read::withheld(db, &viewer, &read::view(db, &work)?)
        })
        .await
        .map_err(BtccError::from)
    }
}
