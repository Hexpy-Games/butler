//! Latest instruction attendance and sticky connector origin for a child.
use super::*;
use crate::btcc::ScheduleRunContext;
use butler_canon::store::opened_below_sql;
use rusqlite::Connection;

use super::super::StorageResult;

pub(in crate::btcc::storage) fn opened_below(
    db: &Connection,
    child_session: &str,
) -> StorageResult<bool> {
    let opened = opened_below_sql("?1", "openedOutside");
    db.query_row(&format!("SELECT {opened}"), [child_session], |row| {
        row.get(0)
    })
    .map_err(StorageError::sqlite)
}

impl SqliteSubsessionRepository {
    pub(crate) async fn opened_outside(&self, session: String) -> StorageResult<bool> {
        self.storage
            .read(move |db| opened_below(db, &session))
            .await
    }

    pub(crate) async fn instruction_run_context(
        &self,
        session: String,
    ) -> Result<Option<ScheduleRunContext>, StorageError> {
        self.storage.execute(move |db| {
            let raw: Option<String> = db.query_row(
                "SELECT c.instruction_run_context_json FROM btcc_subsession_delegations c JOIN btcc_session_relations r USING(relation_id) WHERE r.child_session_id=?1",
                [session], |r| r.get::<_, Option<String>>(0),
            ).optional().map_err(StorageError::sqlite)?.flatten();
            raw.map(|raw| serde_json::from_str(&raw).map_err(context_error)).transpose()
        }).await
    }

    pub(crate) async fn next_run_context(
        &self,
        session: String,
        initial: Option<ScheduleRunContext>,
    ) -> Result<Option<ScheduleRunContext>, StorageError> {
        self.storage
            .execute(move |db| current(db, &session, initial))
            .await
    }

    pub(crate) async fn restrict_instruction_context(
        &self,
        relation: String,
        incoming: Option<ScheduleRunContext>,
    ) -> Result<(), StorageError> {
        self.storage.execute(move |db| {
            let raw: Option<String> = db.query_row(
                "SELECT instruction_run_context_json FROM btcc_subsession_delegations WHERE relation_id=?1",
                [&relation], |r| r.get::<_, Option<String>>(0),
            ).optional().map_err(StorageError::sqlite)?.flatten();
            let previous: Option<ScheduleRunContext> = raw.map(|raw| serde_json::from_str(&raw).map_err(context_error))
                .transpose()?;
            let mut run = incoming.unwrap_or_else(ScheduleRunContext::attended);
            if let Some(previous) = previous {
                run.connector_event |= previous.connector_event;
                run.delivered |= previous.delivered;
                run.exact_addresses |= previous.exact_addresses;
            }
            let encoded = serde_json::to_string(&run).map_err(context_error)?;
            let changed = db.execute("UPDATE btcc_subsession_delegations SET instruction_run_context_json=?2 WHERE relation_id=?1",
                params![relation, encoded]).map_err(StorageError::sqlite)?;
            if changed != 1 {
                return Err(StorageError::new(StorageCode::SubsessionRelationMissing, "Missing child instruction context"));
            }
            Ok(())
        }).await
    }
}

fn context_error(error: serde_json::Error) -> StorageError {
    StorageError::new(StorageCode::SubsessionPacketInvalid, error.to_string()).with_source(error)
}

/// Latest attendance, preserving connector provenance from the initial instruction.
/// Outside text opened in this session or below it also marks the run.
pub(super) fn current(
    db: &rusqlite::Connection,
    session: &str,
    initial: Option<ScheduleRunContext>,
) -> Result<Option<ScheduleRunContext>, StorageError> {
    let raw: Option<String> = db.query_row(
        "SELECT c.instruction_run_context_json FROM btcc_subsession_delegations c JOIN btcc_session_relations r USING(relation_id) WHERE r.child_session_id=?1",
        [session], |r| r.get::<_, Option<String>>(0),
    ).optional().map_err(StorageError::sqlite)?.flatten();
    let mut run = if let Some(raw) = raw {
        let mut run: ScheduleRunContext = serde_json::from_str(&raw).map_err(context_error)?;
        if let Some(initial) = initial {
            run.connector_event |= initial.connector_event;
            run.delivered |= initial.delivered;
            run.exact_addresses |= initial.exact_addresses;
        }
        Some(run)
    } else {
        initial
    };
    if opened_below(db, session)? {
        run.get_or_insert_with(ScheduleRunContext::attended)
            .connector_event = true;
    }
    Ok(run)
}
