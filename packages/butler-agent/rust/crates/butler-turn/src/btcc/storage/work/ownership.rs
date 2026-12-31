//! Whose Work it is, from the turns that worked on it.

use rusqlite::Connection;
use serde_json::Value;

use crate::btcc::authority::questions::question_followup_text;
use crate::btcc::storage::common::json;
use crate::btcc::storage::tool_journal::{AskedBy, asked_by};
use crate::btcc::{BtccError, StorageCode};

use super::{BtccStorage, STEWARD_OWNED_WORKS_SQL, StorageError, StorageResult, common, read};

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
        // The runtime cannot tell whether typed words order work.
        if !matches!(user_typed_for(db, &turn), Ok(false)) {
            return Ok(true);
        }
        found = true;
    }
    Ok(!found)
}

/// Whether the user typed text for this turn, in an answer or on an approval card.
fn user_typed_for(db: &Connection, turn_id: &str) -> StorageResult<bool> {
    let (context, message) = db
        .query_row(
            "SELECT context_json, original_message FROM btcc_turns WHERE turn_id=?1",
            [turn_id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .map_err(StorageError::sqlite)?;
    let context = json(&context, StorageCode::InvalidTurnContext)?;
    let origin = context.get("messageOrigin").and_then(Value::as_str);
    if origin == Some("question_followup") && !question_followup_text(&message, false).is_empty() {
        return Ok(true);
    }

    let mut statement = db
        .prepare(
            "SELECT capability, private_alternative_input FROM btcc_authority_requests
             INDEXED BY idx_btcc_authority_typed
             WHERE source_turn_id=?1 AND private_alternative_input IS NOT NULL",
        )
        .map_err(StorageError::sqlite)?;
    let inputs = statement
        .query_map([turn_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(StorageError::sqlite)?;
    for input in inputs {
        let (capability, raw) = input.map_err(StorageError::sqlite)?;
        let text = if capability == "ask_user" {
            question_followup_text(&raw, false)
        } else {
            raw
        };
        if !text.is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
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
    /// Whether opening Work would close open Work the user asked for.
    /// A project keeps a Work open while a Steward works on it; a general chat does not.
    pub async fn users_work_open(&self, session: String, turn: String) -> Result<bool, BtccError> {
        self.read(move |db| {
            if common::bound(db, &turn)?.is_some() {
                return Ok(false);
            }
            let mut statement = db
                .prepare(&format!(
                    "SELECT work_id FROM btcc_guided_works
                     WHERE session_id=?1 AND status IN ('open','blocked')
                     AND NOT (scope_kind='project' AND work_id IN ({STEWARD_OWNED_WORKS_SQL}))"
                ))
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
        turn: String,
        work: Option<String>,
    ) -> Result<bool, BtccError> {
        self.read(move |db| {
            if asked_by(db, &turn)? != AskedBy::Butler {
                return Ok(false);
            }
            match work {
                Some(work) => Ok(!users(db, &work)?),
                None => Ok(true),
            }
        })
        .await
        .map_err(BtccError::from)
    }

    /// Whether the Work holds outside text for this viewer.
    /// A missing guided Work row counts as outside text only if the viewer marks it as outside.
    pub async fn work_holds_outside(
        &self,
        viewer: String,
        work: String,
    ) -> Result<(bool, bool), BtccError> {
        self.read(move |db| {
            if common::work(db, &work)?.is_none() {
                return Ok((
                    work.starts_with("guided-work-") && read::viewer_marks(db, &viewer)?,
                    false,
                ));
            }
            read::withheld(db, &viewer, &read::view(db, &work)?)
        })
        .await
        .map_err(BtccError::from)
    }
}
