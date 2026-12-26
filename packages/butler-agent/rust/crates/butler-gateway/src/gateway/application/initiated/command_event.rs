//! Rows of background command events: one waiting row per waking command, and the
//! held rows that collect their news until a reply can start.
use super::super::{
    AppStorageError, admission_identity::canonical_client_id, storage::AppStorageCode,
};
use super::command_delivery::{access, context, hour_start};
use super::outbox::json_error;
use butler_platform::background_process::{LINE_BYTES, LINE_LIMIT};
use butler_runtime::background_commands::WaitingCommand;
use butler_turn::btcc::{AccessMode, ScheduleRunContext};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Makes the id of a new held row.
pub(super) type NewId<'a> = &'a dyn Fn() -> String;

#[derive(Serialize, Deserialize)]
struct Waiting {
    access: String,
    schedule_run: Option<Value>,
    command: String,
    wake: String,
    #[serde(default)]
    title: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Held {
    pub(super) access: String,
    pub(super) schedule_run: Option<Value>,
    pub(super) commands: Vec<Reported>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Reported {
    pub(super) job: String,
    pub(super) command: String,
    #[serde(default)]
    pub(super) title: Option<String>,
    pub(super) lines: Vec<SavedLine>,
    pub(super) cut: Option<u64>,
    pub(super) end: Option<End>,
    /// Output not carried here went with the command's log.
    #[serde(default)]
    pub(super) output_lost: bool,
}

#[derive(Serialize, Deserialize)]
pub(super) struct SavedLine {
    pub(super) text: String,
    pub(super) start: u64,
    pub(super) end: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub(super) enum End {
    Exited {
        exit_code: Option<i32>,
        last_line: String,
    },
    Restarted,
}

/// What one command adds to a held row.
pub(super) struct News {
    pub(super) job: String,
    pub(super) lines: Vec<SavedLine>,
    pub(super) cut: Option<u64>,
    pub(super) end: Option<End>,
    pub(super) output_lost: bool,
}

impl Held {
    /// Adds a command's news within the row's line limits; whether the row changed.
    fn add(&mut self, waiting: &Waiting, news: News) -> bool {
        if news.lines.is_empty() && news.cut.is_none() && news.end.is_none() {
            return false;
        }
        let saved = self.commands.iter().flat_map(|reported| &reported.lines);
        let (mut count, mut bytes) = saved.fold((0, 0), |(count, bytes), line| {
            (count + 1, bytes + line.text.len())
        });
        let found = self.commands.iter().position(|item| item.job == news.job);
        let at = found.unwrap_or_else(|| {
            self.commands.push(Reported {
                job: news.job,
                command: waiting.command.clone(),
                title: waiting.title.clone(),
                lines: Vec::new(),
                cut: None,
                end: None,
                output_lost: false,
            });
            self.commands.len() - 1
        });
        let Some(reported) = self.commands.get_mut(at) else {
            return false;
        };
        let shape = |item: &Reported| {
            let ended = item.end.is_some();
            (item.lines.len(), item.cut, ended, item.output_lost)
        };
        let before = shape(reported);
        for line in news.lines {
            if reported.cut.is_some() {
                break;
            }
            if count >= LINE_LIMIT || bytes + line.text.len() > LINE_BYTES {
                reported.cut = Some(line.start);
                break;
            }
            count += 1;
            bytes += line.text.len();
            reported.lines.push(line);
        }
        reported.cut = reported.cut.or(news.cut);
        if news.end.is_some() {
            reported.end = news.end;
        }
        reported.output_lost |= news.output_lost;
        before != shape(reported)
    }
}

/// Runs `write` in one savepoint, also inside a caller's transaction.
fn atomically<T>(
    db: &Connection,
    write: impl FnOnce() -> Result<T, AppStorageError>,
) -> Result<T, AppStorageError> {
    db.execute_batch("SAVEPOINT command_event")
        .map_err(AppStorageError::sqlite)?;
    let result = write();
    db.execute_batch(if result.is_ok() {
        "RELEASE command_event"
    } else {
        "ROLLBACK TO command_event; RELEASE command_event"
    })
    .map_err(AppStorageError::sqlite)?;
    result
}

fn decode<T: serde::de::DeserializeOwned>(raw: &str) -> Result<T, AppStorageError> {
    serde_json::from_str(raw).map_err(json_error)
}

pub(super) fn encode(value: &impl Serialize) -> Result<String, AppStorageError> {
    serde_json::to_string(value).map_err(json_error)
}

fn waiting_id(job: &str) -> String {
    format!("command-{job}")
}

fn drop_waiting(db: &Connection, job: &str) -> Result<(), AppStorageError> {
    db.execute(
        "DELETE FROM app_initiated_messages WHERE id=?1 AND state='waiting'",
        [waiting_id(job)],
    )
    .map_err(AppStorageError::sqlite)?;
    Ok(())
}

pub(super) fn wait(
    db: &Connection,
    command: WaitingCommand,
    now: &str,
) -> Result<(), AppStorageError> {
    db.query_row(
        "SELECT 1 FROM chats WHERE id=?1 AND archived=0",
        [&command.chat],
        |_| Ok(()),
    )
    .optional()
    .map_err(AppStorageError::sqlite)?
    .ok_or_else(|| AppStorageError::new(AppStorageCode::SessionNotFound, "Session not found."))?;
    let payload = encode(&Waiting {
        access: command.request.access,
        schedule_run: command.request.schedule_run,
        command: command.command,
        wake: command.request.on.as_str().into(),
        title: Some(command.request.title),
    })?;
    db.execute("INSERT INTO app_initiated_messages(id,chat_id,kind,source_key,text,payload_json,state,created_at) VALUES(?1,?2,'command_event',?3,'',?4,'waiting',?5)",
        params![waiting_id(&command.job), command.chat, format!("command:{}", command.job), payload, now])
        .map_err(AppStorageError::sqlite)?;
    Ok(())
}

/// Appends to the chat's newest unclaimed held row of the same permission and run
/// context, or starts one; whether held content changed.
fn append(
    db: &Connection,
    chat: &str,
    waiting: &Waiting,
    news: News,
    now: &str,
    new_id: NewId<'_>,
) -> Result<bool, AppStorageError> {
    let rows = db
        .prepare_cached("SELECT id,payload_json FROM app_initiated_messages WHERE chat_id=?1 AND kind='command_event' AND state='held' AND posting=0 ORDER BY created_at DESC,rowid DESC")
        .map_err(AppStorageError::sqlite)?
        .query_map([chat], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(AppStorageError::sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(AppStorageError::sqlite)?;
    for (id, raw) in rows {
        let mut held: Held = decode(&raw)?;
        if held.access != waiting.access || held.schedule_run != waiting.schedule_run {
            continue;
        }
        let changed = held.add(waiting, news);
        if changed {
            db.execute(
                "UPDATE app_initiated_messages SET payload_json=?1 WHERE id=?2",
                params![encode(&held)?, id],
            )
            .map_err(AppStorageError::sqlite)?;
        }
        return Ok(changed);
    }
    let mut held = Held {
        access: waiting.access.clone(),
        schedule_run: waiting.schedule_run.clone(),
        commands: Vec::new(),
    };
    if !held.add(waiting, news) {
        return Ok(false);
    }
    let id = new_id();
    db.execute("INSERT INTO app_initiated_messages(id,chat_id,kind,source_key,text,payload_json,state,created_at) VALUES(?1,?2,'command_event',?3,'',?4,'held',?5)",
        params![id, chat, format!("command-event:{id}"), encode(&held)?, now])
        .map_err(AppStorageError::sqlite)?;
    Ok(true)
}

/// Saves a command's news; nothing when it no longer waits.
pub(super) fn record(
    db: &Connection,
    news: News,
    ended: bool,
    now: &str,
    new_id: NewId<'_>,
) -> Result<bool, AppStorageError> {
    let row: Option<(String, String)> = db
        .query_row(
            "SELECT chat_id,payload_json FROM app_initiated_messages WHERE id=?1 AND state='waiting'",
            [waiting_id(&news.job)],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(AppStorageError::sqlite)?;
    let Some((chat, raw)) = row else {
        return Ok(false);
    };
    let waiting: Waiting = decode(&raw)?;
    atomically(db, || {
        let job = news.job.clone();
        let changed = append(db, &chat, &waiting, news, now, new_id)?;
        if ended {
            drop_waiting(db, &job)?;
        }
        Ok(changed)
    })
}

/// Applies `change` to each command's news in unclaimed held rows and drops what is left empty.
fn rewrite(db: &Connection, change: impl Fn(&mut Reported)) -> Result<(), AppStorageError> {
    let rows = db
        .prepare_cached("SELECT id,payload_json FROM app_initiated_messages WHERE state='held' AND kind='command_event' AND posting=0")
        .map_err(AppStorageError::sqlite)?
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(AppStorageError::sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(AppStorageError::sqlite)?;
    for (id, raw) in rows {
        let mut held: Held = decode(&raw)?;
        held.commands.iter_mut().for_each(&change);
        held.commands
            .retain(|item| !item.lines.is_empty() || item.cut.is_some() || item.end.is_some());
        if held.commands.is_empty() {
            db.execute("DELETE FROM app_initiated_messages WHERE id=?1", [id])
                .map_err(AppStorageError::sqlite)?;
            continue;
        }
        let payload = encode(&held)?;
        if payload != raw {
            db.execute(
                "UPDATE app_initiated_messages SET payload_json=?1 WHERE id=?2",
                params![payload, id],
            )
            .map_err(AppStorageError::sqlite)?;
        }
    }
    Ok(())
}

/// The conversation read the log range `from..to`, and with `end` how the command finished.
pub(super) fn read(
    db: &Connection,
    job: &str,
    from: u64,
    to: u64,
    end: bool,
) -> Result<(), AppStorageError> {
    atomically(db, || {
        rewrite(db, |reported| {
            if reported.job != job {
                return;
            }
            reported
                .lines
                .retain(|line| line.start < from || line.end > to);
            if reported.cut.is_some_and(|cut| from <= cut && to > cut) {
                reported.cut = None;
            }
            if end {
                reported.end = None;
            }
        })
    })
}

pub(super) fn withdraw(db: &Connection, job: &str) -> Result<(), AppStorageError> {
    atomically(db, || {
        drop_waiting(db, job)?;
        rewrite(db, |reported| {
            if reported.job != job {
                return;
            }
            reported.lines.clear();
            reported.cut = None;
            reported.end = None;
        })
    })
}

pub(in crate::gateway::application) fn withdraw_chat(
    db: &Connection,
    chat: &str,
) -> Result<(), AppStorageError> {
    db.execute("UPDATE app_initiated_messages SET state='withdrawn',posting=0 WHERE chat_id=?1 AND kind IN ('command_event','command_limit') AND state IN ('waiting','held')", [chat])
        .map_err(AppStorageError::sqlite)?;
    Ok(())
}

/// Removes a deleted chat's rows. A woken reply posted within the last hour
/// still counts against the hourly limit, so it stays as a row holding nothing
/// of the chat; such rows from before that go here too.
pub(in crate::gateway::application) fn delete_chat(
    db: &Connection,
    chat: &str,
    now: &str,
) -> Result<(), AppStorageError> {
    let since = hour_start(now)?;
    db.execute("UPDATE app_initiated_messages SET id=lower(hex(randomblob(16))),chat_id='',source_key='deleted:'||lower(hex(randomblob(16))),text='',payload_json='{}',message_id=NULL,reason=NULL,state='deleted' WHERE chat_id=?1 AND kind='command_event' AND posted_at>?2", params![chat, since])
        .map_err(AppStorageError::sqlite)?;
    db.execute(
        "DELETE FROM app_initiated_messages WHERE chat_id=?1 OR (kind='command_event' AND state='deleted' AND posted_at<=?2)",
        params![chat, since],
    )
    .map_err(AppStorageError::sqlite)?;
    Ok(())
}

/// Commands that wait but no longer live ended with the previous process, and
/// no command that is gone has a log left to read.
pub(super) fn reconcile(
    db: &Connection,
    living: &dyn Fn(&str) -> bool,
    now: &str,
    new_id: NewId<'_>,
) -> Result<bool, AppStorageError> {
    let rows = db
        .prepare_cached("SELECT id,chat_id,payload_json FROM app_initiated_messages WHERE state='waiting' AND kind='command_event' ORDER BY created_at,rowid")
        .map_err(AppStorageError::sqlite)?
        .query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        })
        .map_err(AppStorageError::sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(AppStorageError::sqlite)?;
    atomically(db, || {
        let mut changed = false;
        for (id, chat, raw) in rows {
            let job = id.strip_prefix("command-").unwrap_or(&id);
            if living(job) {
                continue;
            }
            let waiting: Waiting = decode(&raw)?;
            let news = News {
                job: job.into(),
                lines: Vec::new(),
                cut: None,
                end: Some(End::Restarted),
                output_lost: waiting.wake == "output",
            };
            changed |= append(db, &chat, &waiting, news, now, new_id)?;
            drop_waiting(db, job)?;
        }
        rewrite(db, |reported| {
            reported.output_lost |= reported.cut.is_some() && !living(&reported.job);
        })?;
        Ok(changed)
    })
}

/// The user's own message ends a run of woken replies.
pub(in crate::gateway::application) fn answered(
    db: &Connection,
    chat: &str,
) -> Result<(), AppStorageError> {
    atomically(db, || {
        db.execute("UPDATE app_initiated_messages SET state='answered' WHERE chat_id=?1 AND kind='command_event' AND state='posted'", [chat])
            .map_err(AppStorageError::sqlite)?;
        db.execute("DELETE FROM app_initiated_messages WHERE chat_id=?1 AND kind='command_limit' AND state='held'", [chat])
            .map_err(AppStorageError::sqlite)?;
        Ok(())
    })
}

/// Marks a claimed event posted as the message being admitted; `false` for any other client id.
pub(in crate::gateway::application) fn post(
    db: &Connection,
    id: &str,
    text: &str,
    now: &str,
) -> Result<bool, AppStorageError> {
    let event: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM app_initiated_messages WHERE id=?1 AND kind='command_event')",
            [id],
            |r| r.get(0),
        )
        .map_err(AppStorageError::sqlite)?;
    if !event {
        return Ok(false);
    }
    let changed = db.execute("UPDATE app_initiated_messages SET state='posted',posting=0,reason=NULL,next_attempt_at=NULL,text=?1,message_id=?2,posted_at=?3 WHERE id=?4 AND kind='command_event' AND state='held' AND posting=1",
        params![text, canonical_client_id(id), now, id])
        .map_err(AppStorageError::sqlite)?;
    if changed == 0 {
        return Err(AppStorageError::new(
            AppStorageCode::QueuedMessageChanged,
            "The command event was withdrawn.",
        ));
    }
    Ok(true)
}

/// The permission and run context a fresh retry of a woken reply keeps.
pub(in crate::gateway::application) fn retry_context(
    db: &Connection,
    message_id: &str,
) -> Result<Option<(AccessMode, Option<ScheduleRunContext>)>, AppStorageError> {
    let row: Option<(String, String)> = db
        .query_row(
            "SELECT chat_id,payload_json FROM app_initiated_messages WHERE message_id=?1 AND kind='command_event'",
            [message_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(AppStorageError::sqlite)?;
    row.map(|(chat, raw)| {
        let held: Held = decode(&raw)?;
        Ok((access(db, &chat, &held)?, context(&held)))
    })
    .transpose()
}

/// The retried message is the same event, so it keeps its row's marks.
pub(in crate::gateway::application) fn copy_for_retry(
    db: &Connection,
    source_turn: &str,
    message_id: &str,
    now: &str,
) -> Result<(), AppStorageError> {
    db.execute("INSERT INTO app_initiated_messages(id,chat_id,kind,source_key,text,payload_json,state,message_id,created_at,posted_at) SELECT ?1,i.chat_id,i.kind,?1,i.text,i.payload_json,'retried',?2,?3,NULL FROM app_initiated_messages i JOIN turns t ON t.user_message_id=i.message_id WHERE t.id=?4 AND i.kind='command_event'",
        params![format!("command-retry:{source_turn}"), message_id, now, source_turn])
        .map_err(AppStorageError::sqlite)?;
    Ok(())
}

/// What the reply's caption names.
pub(super) fn origin(payload: &str) -> Result<Value, AppStorageError> {
    let held: Held = decode(payload)?;
    Ok(json!({
        "title": held.commands.first().and_then(|item| item.title.as_deref()),
        "count": held.commands.len(),
    }))
}
