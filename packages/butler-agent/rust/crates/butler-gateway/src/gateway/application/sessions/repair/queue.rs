//! A closing chat's waiting work: its queued rows, queued schedule runs and
//! held turn-starting posts, then its pause. Each closes through its own
//! terminal transition, so nothing releases it later.
use rusqlite::{Connection, params};
use serde_json::json;

use super::{Candidates, ChatClose, Closed, REPAIRED, canon_step, fail_turn, open_turn, sql};
use crate::gateway::application::{
    AppIdentityClock, automations,
    events::{self, EventSubscribers},
    service,
    storage::AppStorageError,
};

/// Posts that start a turn when the gate releases them.
const TURN_POSTS: &str = "('work_result','canon_step','pattern_run','command_event')";

pub(super) fn read_held(db: &Connection, read: &mut Candidates) -> Result<(), AppStorageError> {
    let runs = db
        .prepare("SELECT id,target_session_id FROM app_automation_runs WHERE state='queued'")
        .map_err(sql)?
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(sql)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sql)?;
    for (run, chat) in runs {
        read.runs.entry(chat).or_default().push(run);
    }
    let posts = db
        .prepare(&format!(
            "SELECT id,chat_id,kind,CASE WHEN kind='canon_step' THEN source_key END,\
             json_extract(payload_json,'$.epic_id'),json_extract(payload_json,'$.session_id') \
             FROM app_initiated_messages WHERE state='held' AND kind IN {TURN_POSTS}"
        ))
        .map_err(sql)?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                canon_step(row, 3)?,
            ))
        })
        .map_err(sql)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sql)?;
    for (post, chat, kind, step) in posts {
        read.posts.entry(chat).or_default().push((post, kind, step));
    }
    Ok(())
}

pub(super) fn close_waiting(
    tx: &Connection,
    subscribers: &EventSubscribers,
    clock: &dyn AppIdentityClock,
    close: &ChatClose<'_>,
    closed: &mut Closed,
) -> Result<(), AppStorageError> {
    let (work, now) = (close.work, clock.now_iso());
    let chat = work.chat.as_str();
    for row in &work.queued {
        // A row queued after the read, a held Canon step or a replay of a live turn stays.
        let seen: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM session_queued_messages WHERE id=?1 AND state='queued' AND updated_at=?2)",
                params![row.id, row.updated_at],
                |r| r.get(0),
            )
            .map_err(sql)?;
        let turn = row.turn_id.as_deref();
        if !seen || close.held.contains(&row.id) || turn.is_some_and(|t| close.live.contains(t)) {
            continue;
        }
        fail_queue_row(tx, subscribers, chat, &row.id, turn, &now)?;
        closed.queued += 1;
        match turn {
            // A queued row linked to a turn replays that turn: it closes too.
            Some(turn) if open_turn(tx, turn)? => {
                fail_turn(tx, subscribers, clock, chat, turn, &now)?;
                closed.turns += 1;
                closed.failed_turns.push(turn.to_owned());
            }
            None if row.step.is_some() => closed.receipts.push((row.id.clone(), true)),
            _ => {}
        }
    }
    for run in &work.runs {
        if automations::settle_queued_run(tx, subscribers, run, "failed", Some(REPAIRED), &now)? {
            closed.queued += 1;
        }
    }
    for (post, kind, _) in work
        .posts
        .iter()
        .filter(|(post, ..)| !close.held.contains(post))
    {
        // As a permanent delivery failure closes a held post.
        let changed = tx
            .execute(
                "UPDATE app_initiated_messages SET state='failed',posting=0,reason=?1,next_attempt_at=NULL WHERE id=?2 AND state='held' AND posting=0",
                params![REPAIRED, post],
            )
            .map_err(sql)?;
        if changed == 1 {
            closed.queued += 1;
            if kind == "canon_step" {
                closed.receipts.push((post.clone(), false));
            }
        }
    }
    let deleted = tx
        .execute("DELETE FROM session_queue_pauses WHERE chat_id=?1", [chat])
        .map_err(sql)?;
    closed.queues += u64::from(deleted > 0);
    Ok(())
}

/// Fails one queued or dispatching row and releases its claim.
pub(super) fn fail_queue_row(
    db: &Connection,
    subscribers: &EventSubscribers,
    chat: &str,
    row: &str,
    turn: Option<&str>,
    now: &str,
) -> Result<bool, AppStorageError> {
    let changed = db
        .execute(
            "UPDATE session_queued_messages SET state='failed',safe_error_code=?1,claim_id=NULL,claim_owner=NULL,claimed_at=NULL,lease_expires_at=NULL,updated_at=?2 \
             WHERE id=?3 AND state IN ('queued','dispatching')",
            params![REPAIRED, now, row],
        )
        .map_err(sql)?;
    if changed == 1 {
        events::append(
            db,
            subscribers,
            "session_queue.changed",
            turn,
            service::map(
                &json!({"session_id":chat,"queued_message_id":row,"action":"failed","safe_error_code":REPAIRED}),
            )?,
            now,
        )?;
    }
    Ok(changed == 1)
}
