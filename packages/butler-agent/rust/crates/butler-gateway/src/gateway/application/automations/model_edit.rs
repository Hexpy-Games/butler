use rusqlite::{Connection, params};
use serde_json::json;

use super::{records, store};
use crate::gateway::application::{AppStorageError, EventSubscribers};

pub(in crate::gateway::application) fn replace_automation_model(
    db: &Connection,
    subscribers: &EventSubscribers,
    from: &str,
    to: &str,
    now: &str,
) -> Result<(), AppStorageError> {
    let mut statement = db
        .prepare(
            "UPDATE app_automations SET model = ?1, updated_at = ?2
         WHERE state != 'deleted' AND model = ?3 RETURNING id",
        )
        .map_err(AppStorageError::sqlite)?;
    let ids = statement
        .query_map(params![to, now, from], |row| row.get::<_, String>(0))
        .map_err(AppStorageError::sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(AppStorageError::sqlite)?;
    for id in ids {
        let automation = store::detail(records::active(db, &id)?);
        store::publish(
            db,
            subscribers,
            "automation.updated",
            &json!({"automation":automation.summary}),
            now,
        )?;
    }
    Ok(())
}
