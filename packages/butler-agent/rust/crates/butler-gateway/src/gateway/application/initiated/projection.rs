//! Indexed origin projection shared by reads and live events.
use super::super::AppStorageError;
use crate::gateway::MessageRecord;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{Value, json};

/// The turn an assistant message answers for (a fresh retry answers for the turn
/// it retries), the turn its own turn retries, and when its own turn started.
/// All are absent for another role.
/// `UNION` ends the walk on any data; `CROSS JOIN` keeps every step a lookup by
/// id, whatever the index statistics say.
const ANSWERED_TURN: &str = "WITH RECURSIVE chain(id) AS (\
     SELECT turn_id FROM messages WHERE id=?1 AND role='assistant' AND turn_id IS NOT NULL \
     UNION \
     SELECT t.id FROM chain c CROSS JOIN session_queued_messages q ON q.turn_id=c.id \
     CROSS JOIN turns t ON t.fresh_retry_queue_id=q.id) \
     SELECT id,(SELECT t.id FROM messages m CROSS JOIN session_queued_messages q ON q.turn_id=m.turn_id \
     CROSS JOIN turns t ON t.fresh_retry_queue_id=q.id WHERE m.id=?1 AND t.chat_id=q.chat_id), \
     (SELECT t.created_at FROM messages m CROSS JOIN turns t ON t.id=m.turn_id WHERE m.id=?1) \
     FROM chain c WHERE NOT EXISTS (SELECT 1 FROM session_queued_messages q \
     CROSS JOIN turns t ON t.fresh_retry_queue_id=q.id WHERE q.turn_id=c.id)";

pub(in crate::gateway::application) fn origin(
    db: &Connection,
    id: &str,
) -> Result<Option<Value>, AppStorageError> {
    let (turn, _, _) = answered_turn(db, id)?;
    origin_on(db, id, turn.as_deref())
}

/// Sets an assistant record's origin, the turn its reply retries, and its own turn's start.
pub(in crate::gateway::application) fn set_origin(
    db: &Connection,
    message: &mut MessageRecord,
) -> Result<(), AppStorageError> {
    let (turn, retries, started_at) = answered_turn(db, &message.id)?;
    message.initiated = origin_on(db, &message.id, turn.as_deref())?;
    message.retries_turn_id = retries;
    message.turn_started_at = started_at;
    Ok(())
}

type AnsweredTurn = (Option<String>, Option<String>, Option<String>);

fn answered_turn(db: &Connection, id: &str) -> Result<AnsweredTurn, AppStorageError> {
    db.prepare_cached(ANSWERED_TURN)
        .and_then(|mut walk| {
            walk.query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .optional()
        })
        .map(Option::unwrap_or_default)
        .map_err(AppStorageError::sqlite)
}

fn origin_on(
    db: &Connection,
    id: &str,
    turn: Option<&str>,
) -> Result<Option<Value>, AppStorageError> {
    // A reply to a Butler-written step, whose request row is hidden (message_visibility), carries the step's origin.
    let step: Option<(String, String)> = db.query_row("SELECT i.kind,i.payload_json FROM turns t JOIN app_initiated_messages i ON i.message_id=t.user_message_id WHERE t.id=?1 AND i.kind IN ('canon_step','pattern_run','command_event','connector_event')",[turn],|r|Ok((r.get(0)?, r.get(1)?))).optional().map_err(AppStorageError::sqlite)?;
    if let Some((kind, raw)) = step {
        if kind == "command_event" || kind == "connector_event" {
            let mut value = if kind == "command_event" {
                super::command_event::origin(&raw)?
            } else {
                serde_json::from_str(&raw).map_err(super::outbox::json_error)?
            };
            value["kind"] = json!(kind);
            value["quiet"] = json!(quiet(db, id)?);
            return Ok(Some(value));
        }
        let payload: Value = serde_json::from_str(&raw).map_err(super::outbox::json_error)?;
        let mut value = json!({"kind":kind,"quiet":false,"plan_title":payload["untrusted_content"]["plan_title"],"epic_title":payload["untrusted_content"]["epic_title"],"epic_id":payload["epic_id"]});
        if kind == "pattern_run" {
            value["title"] = payload["title"].clone();
        }
        return Ok(Some(value));
    }
    let work: Option<String> = db.query_row(
        "SELECT json_extract(t.execution_controls_json,'$.subsession_result') FROM turns t WHERE t.id=?1 AND json_valid(t.execution_controls_json) AND json_extract(t.execution_controls_json,'$.subsession_result.child_session_id') IS NOT NULL",
        [turn], |r| r.get(0)).optional().map_err(AppStorageError::sqlite)?;
    if let Some(raw) = work {
        let quiet = self::quiet(db, id)?;
        let context: Value = serde_json::from_str(&raw).map_err(super::outbox::json_error)?;
        return Ok(Some(json!({"kind":"work_result","quiet":quiet,
            "relation_id":context["relation_id"],"work_session_id":context["child_session_id"],
            "work_title":context["safe_title"]})));
    }
    let stored: Option<(String, String, bool)> = db.query_row(
        "SELECT kind,payload_json,quiet FROM app_initiated_messages WHERE message_id=?1 AND message_id IS NOT NULL AND kind!='work_result'",
        [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    ).optional().map_err(AppStorageError::sqlite)?;
    if let Some((kind, payload, quiet)) = stored {
        let mut value: Value = serde_json::from_str(&payload).map_err(super::outbox::json_error)?;
        if kind == "briefing" {
            return Ok(Some(
                json!({"kind":kind,"quiet":quiet,"label":value["title"]}),
            ));
        }
        if let Some(panel) = value.get_mut("panel") {
            super::proposal_panel::redact(panel);
        }
        value["kind"] = json!(kind);
        value["quiet"] = json!(quiet);
        return Ok(Some(value));
    }
    let schedule: Option<(String, Option<String>)> = db
        .query_row(
            "SELECT r.automation_id,i.title FROM turns t
         JOIN app_automation_run_inputs i ON i.message_id=t.user_message_id
         JOIN app_automation_runs r ON r.id=i.run_id
         WHERE t.id=?1
         AND CASE WHEN json_valid(t.execution_controls_json)
         THEN json_extract(t.execution_controls_json,'$.schedule_run') END IS NOT NULL",
            [turn],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(AppStorageError::sqlite)?;
    let quiet = quiet(db, id)?;
    Ok(schedule.map(|(automation, title)| {
        let mut value = json!({"kind":"schedule_report","quiet":quiet,"automation_id":automation});
        if let Some(title) = title {
            value["automation_title"] = json!(title);
        }
        value
    }))
}

/// Both live and read projections use the decision saved with admission/post.
pub(in crate::gateway::application) fn quiet(
    db: &Connection,
    id: &str,
) -> Result<bool, AppStorageError> {
    db.query_row("SELECT COALESCE(i.quiet,t.quiet,0) FROM messages m LEFT JOIN turns t ON t.id=m.turn_id LEFT JOIN app_initiated_messages i ON i.message_id=m.id WHERE m.id=?1 AND m.role='assistant'",
        [id], |r| r.get(0)).optional().map(|v| v.unwrap_or(false)).map_err(AppStorageError::sqlite)
}
