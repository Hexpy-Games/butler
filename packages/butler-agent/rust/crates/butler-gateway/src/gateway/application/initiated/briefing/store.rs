use chrono::Duration;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::{Gate, Settings, clock, outbox, wording};
use crate::gateway::application::AppStorageError;
use butler_runtime::capabilities::report_block::{self, ReportBlock};

const SQL: fn(rusqlite::Error) -> AppStorageError = AppStorageError::sqlite;

pub(super) struct Pending {
    pub due: String,
    pub attempts: i64,
    next_attempt: Option<String>,
}

impl Pending {
    pub(super) fn ready_at(&self, gate: &Gate) -> Result<String, AppStorageError> {
        let retry = self.next_attempt.as_ref().unwrap_or(&gate.now);
        if clock::late(&self.due, &gate.now)?
            && let Some(end) = gate.quiet_until()?
        {
            return Ok(end.max(retry.clone()));
        }
        Ok(retry.clone())
    }
}

pub(super) fn pending(db: &Connection) -> Result<Option<Pending>, AppStorageError> {
    db.query_row("SELECT due_at,attempts,next_attempt_at FROM app_briefings WHERE state='pending' ORDER BY due_at DESC LIMIT 1", [], |r| {
        Ok(Pending { due: r.get(0)?, attempts: r.get(1)?, next_attempt: r.get(2)? })
    }).optional().map_err(SQL)
}

pub(super) fn slot(
    db: &Connection,
    gate: &Gate,
    settings: &Settings,
) -> Result<Option<(String, String)>, AppStorageError> {
    let last: Option<String> = db
        .query_row("SELECT MAX(due_at) FROM app_briefings", [], |r| r.get(0))
        .map_err(SQL)?;
    let Some(last) = last else { return Ok(None) };
    if let Some(due) = clock::latest_slot(&settings.times, &gate.tz, &last, &gate.now)? {
        return Ok(Some((due, gate.now.clone())));
    }
    let lead = db
        .query_row(
            "SELECT lead_minutes FROM app_briefing_install WHERE id=1",
            [],
            |r| r.get(0),
        )
        .map_err(SQL)?;
    let due = clock::next_slot(&settings.times, &gate.tz, &last, &gate.now)?;
    let at = clock::preparation(&due, &last, lead)?;
    Ok(Some((due, at)))
}

pub(super) fn mark(db: &Connection, now: &str, cover: bool) -> Result<(), AppStorageError> {
    db.execute("INSERT OR IGNORE INTO app_briefing_install(id,lead_minutes) VALUES(1,1+((random() & 9223372036854775807)%15))", []).map_err(SQL)?;
    db.execute("INSERT INTO app_briefings(due_at,state,covered_until) VALUES(?1,'mark',?2) ON CONFLICT(due_at) DO UPDATE SET covered_until=COALESCE(excluded.covered_until,covered_until) WHERE state='mark'",
        params![now, cover.then_some(now)]).map_err(SQL)?;
    Ok(())
}

pub(super) fn merge(
    db: &Connection,
    discard_after: Option<&str>,
) -> Result<Option<(String, Option<String>)>, AppStorageError> {
    let row: Option<(String, Option<String>)> = db.query_row(
        "SELECT due_at,today_json FROM app_briefings WHERE state='pending' OR
         (due_at=(SELECT MAX(due_at) FROM app_briefings WHERE state='sent')
          AND EXISTS(SELECT 1 FROM app_initiated_messages WHERE source_key='briefing:'||due_at AND state='held'))
         ORDER BY due_at DESC LIMIT 1",
        [], |r| Ok((r.get(0)?, r.get(1)?))
    ).optional().map_err(SQL)?;
    if let Some((due, _)) = &row {
        if discard_after.is_some_and(|now| due.as_str() > now) {
            db.execute("DELETE FROM app_briefings WHERE due_at=?1", [due])
                .map_err(SQL)?;
        } else {
            db.execute(
                "UPDATE app_briefings SET state='merged',today_json=NULL WHERE due_at=?1",
                [due],
            )
            .map_err(SQL)?;
        }
        db.execute(
            "DELETE FROM app_initiated_messages WHERE source_key='briefing:'||?1 AND state='held'",
            [due],
        )
        .map_err(SQL)?;
        db.execute(
            "UPDATE app_connector_events SET briefed_at=NULL WHERE briefed_at=?1",
            [due],
        )
        .map_err(SQL)?;
    }
    Ok(row)
}

pub(super) fn prepare(db: &Connection, due: &str, gate: &Gate) -> Result<(), AppStorageError> {
    let today = merge(db, None)?.and_then(|(_, today)| today);
    db.execute(
        "INSERT INTO app_briefings(due_at,state,today_json) VALUES(?1,'pending',?2)",
        params![due, today],
    )
    .map_err(SQL)?;
    let cutoff = clock::offset(&gate.now, Duration::days(-30))?;
    db.execute("DELETE FROM app_briefings WHERE due_at<?1 AND due_at<>(SELECT MAX(due_at) FROM app_briefings)
        AND due_at IS NOT (SELECT due_at FROM app_briefings WHERE state IN ('sent','empty','mark') AND covered_until IS NOT NULL ORDER BY covered_until DESC,due_at DESC LIMIT 1)", [cutoff]).map_err(SQL)?;
    Ok(())
}

pub(super) fn period(
    db: &Connection,
    now: &str,
) -> Result<(String, String, String), AppStorageError> {
    let floor = clock::offset(now, Duration::days(-7))?;
    let (covered, mark): (Option<String>, Option<String>) = db.query_row(
        "SELECT (SELECT MAX(covered_until) FROM app_briefings WHERE state IN ('sent','empty','mark')),
           (SELECT covered_until FROM app_briefings WHERE state='mark' AND covered_until IS NOT NULL ORDER BY due_at DESC LIMIT 1)",
        [], |r| Ok((r.get(0)?, r.get(1)?))
    ).map_err(SQL)?;
    let covered = covered.unwrap_or_else(|| floor.clone());
    Ok((
        covered.clone().max(floor.clone()),
        mark.unwrap_or_else(|| floor.clone()).max(floor),
        covered,
    ))
}

pub(super) fn attempt(db: &Connection, row: &Pending, now: &str) -> Result<bool, AppStorageError> {
    let minutes = match row.attempts {
        0 => 5,
        1 => 10,
        2 => 20,
        3 => 40,
        _ => 60,
    };
    let retry = clock::offset(now, Duration::minutes(minutes))?;
    db.execute("UPDATE app_briefings SET attempts=attempts+1,next_attempt_at=?2 WHERE due_at=?1 AND state='pending'",
        params![row.due, retry]).map(|count| count != 0).map_err(SQL)
}

pub(super) fn empty(db: &Connection, due: &str, read_at: &str) -> Result<(), AppStorageError> {
    db.execute("UPDATE app_briefings SET state='empty',today_json=NULL,covered_until=?2 WHERE due_at=?1 AND state='pending'", params![due, read_at]).map_err(SQL)?;
    Ok(())
}

pub(super) fn first_of_day(db: &Connection, day: &str) -> Result<bool, AppStorageError> {
    db.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM app_briefings WHERE state='sent' AND sent_day=?1)",
        [day],
        |r| r.get(0),
    )
    .map_err(SQL)
}

pub(in crate::gateway::application::initiated) fn openings(
    db: &Connection,
    since: Option<&str>,
    limit: i64,
) -> Result<Vec<(String, Value)>, AppStorageError> {
    let mut query = db.prepare_cached("SELECT i.posted_at,i.payload_json FROM app_initiated_messages i
        CROSS JOIN messages m ON m.id=i.message_id WHERE i.chat_id='general' AND i.kind='briefing' AND i.state='posted'
        AND i.posted_at>=COALESCE(?1,'') AND m.rowid>COALESCE((SELECT MAX(last_rowid) FROM app_general_history),0)
        ORDER BY i.posted_at DESC,i.rowid DESC LIMIT ?2").map_err(SQL)?;
    query
        .query_map(params![since, limit], |r| {
            Ok((r.get(0)?, r.get::<_, String>(1)?))
        })
        .map_err(SQL)?
        .map(|row| {
            let (at, raw) = row.map_err(SQL)?;
            Ok((at, serde_json::from_str(&raw).map_err(outbox::json_error)?))
        })
        .collect()
}

pub(super) struct Written {
    pub due: String,
    pub read_at: String,
    pub day: String,
    pub language: String,
    pub report: ReportBlock,
    pub mail: Vec<String>,
}

pub(super) fn send(db: &mut Connection, written: Written) -> Result<(), AppStorageError> {
    let tx = db.savepoint().map_err(SQL)?;
    let Written {
        due,
        read_at,
        day,
        language,
        report,
        mail,
    } = written;
    if tx.execute("UPDATE app_briefings SET state='sent',today_json=NULL,covered_until=?2,sent_day=?3 WHERE due_at=?1 AND state='pending'", params![due, read_at, day]).map_err(SQL)? == 0 {
        return Ok(());
    }
    let source = format!("briefing:{due}");
    let text = report_block::fallback_text(&report, |count| wording::more(&language, count));
    if report
        .groups
        .iter()
        .flat_map(|group| &group.items)
        .any(|item| item.kind == "place")
    {
        tx.execute("UPDATE app_briefing_install SET place_asked_at=?1 WHERE id=1 AND place_asked_at IS NULL", [&read_at]).map_err(SQL)?;
    }
    let payload = json!({"report": report, "title": wording::label(&language)});
    outbox::enqueue(
        &tx,
        (&source, "general"),
        &source,
        "briefing",
        &text,
        &payload,
        &read_at,
    )?;
    tx.execute("UPDATE app_initiated_messages SET next_attempt_at=?1,bypass_quiet_hours=1 WHERE source_key=?2", params![due, source]).map_err(SQL)?;
    let mut mark = tx.prepare_cached("UPDATE app_connector_events SET briefed_at=?1 WHERE event_id=?2 AND briefed_at IS NULL").map_err(SQL)?;
    for id in mail {
        mark.execute(params![due, id]).map_err(SQL)?;
    }
    drop(mark);
    tx.commit().map_err(SQL)
}
