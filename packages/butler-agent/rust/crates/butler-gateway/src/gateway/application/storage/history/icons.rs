use super::AppStorageError;
use crate::gateway::application::shell::REPOSITORY_URL;
use rusqlite::Connection;
use serde_json::Value;

/// Whether showing a link may ask its site for an icon: content from a turn that began outside Butler, or of unknown origin, may name a site only to be contacted.
pub(super) fn may_fetch(
    db: &Connection,
    host: &str,
    turn: Option<&str>,
) -> Result<Value, AppStorageError> {
    if let Some(turn) = turn {
        let withheld: bool = db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM turns t
                 JOIN session_queued_messages q ON q.turn_id=t.id
                 WHERE t.id=?1 AND q.app_posted=1 AND t.outside_text IS NOT 0)",
                [turn],
                |row| row.get(0),
            )
            .map_err(AppStorageError::sqlite)?;
        if withheld {
            return Ok(Value::Bool(false));
        }
        let (unicode, _) = idna::domain_to_unicode(host);
        let unicode = unicode.to_lowercase();
        let mut statement = db
            .prepare_cached(
                "SELECT m.text,m.blocks_json FROM turns t
                 JOIN messages m INDEXED BY messages_assistant_turn_idx
                   ON m.chat_id=t.chat_id AND m.turn_id=t.id AND m.role='assistant'
                 WHERE t.id=?1 AND json_valid(t.execution_controls_json)
                   AND json_extract(t.execution_controls_json,'$.schedule_run.connector_event') IS NOT 1
                   AND NOT EXISTS(SELECT 1 FROM session_queued_messages q WHERE q.turn_id=t.id
                     AND CASE WHEN json_valid(q.control_resolution_json)
                         THEN json_extract(q.control_resolution_json,'$.message_origin')
                         END IN ('connector',?2))",
            )
            .map_err(AppStorageError::sqlite)?;
        let mut rows = statement
            .query([turn, butler_turn::btcc::OUTSIDE_STEP_ORIGIN])
            .map_err(AppStorageError::sqlite)?;
        while let Some(row) = rows.next().map_err(AppStorageError::sqlite)? {
            for column in 0..2 {
                let value: Option<String> = row.get(column).map_err(AppStorageError::sqlite)?;
                if value.is_some_and(|value| {
                    let value = value.to_lowercase();
                    value.contains(host) || value.contains(&unicode)
                }) {
                    return Ok(Value::Bool(true));
                }
            }
        }
    }

    let mut visits = db
        .prepare_cached("SELECT 1 FROM browser_history_url WHERE url>=?1 AND url<?2")
        .map_err(AppStorageError::sqlite)?;
    for scheme in ["https", "http"] {
        if visits
            .exists([format!("{scheme}://{host}/"), format!("{scheme}://{host}0")])
            .map_err(AppStorageError::sqlite)?
        {
            return Ok(Value::Bool(true));
        }
    }

    let bookmark = db
        .prepare_cached(
            "SELECT 1 FROM browser_library INDEXED BY browser_library_site_time
             WHERE kind='bookmark' AND site=?1",
        )
        .and_then(|mut statement| statement.exists([host]))
        .map_err(AppStorageError::sqlite)?;
    Ok(Value::Bool(
        bookmark || url::Url::parse(REPOSITORY_URL).is_ok_and(|url| url.host_str() == Some(host)),
    ))
}
