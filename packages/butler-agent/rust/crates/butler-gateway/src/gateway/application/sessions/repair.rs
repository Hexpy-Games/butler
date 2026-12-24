//! Settings › 대화 오류 수정: closes App turns nothing can move forward, their
//! queue and stuck subtasks. It only closes: it never starts, resumes, drains
//! or deletes anything, and never wakes the dispatcher.
use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Map, Value, json};

use crate::gateway::application::{
    AppApplication, AppIdentityClock, app_error, events::EventSubscribers, projection, service,
    storage::AppStorageError,
};
use crate::gateway::{AppLiveWork, GatewayApplicationError, app_session_hint};

mod holds;
mod queue;
use holds::{CanonStep, STEP_COLUMNS, STEP_JOIN, canon_step};

const REPAIRED: &str = "conversation_repaired";
const TERMINAL: &str = "('delivered','cancelled','failed','runtime_fault')";

#[derive(Clone)]
struct QueueClaim {
    id: String,
    state: String,
    claim_id: Option<String>,
    claim_owner: Option<String>,
    lease_expires_at: Option<String>,
    step: Option<CanonStep>,
}

#[derive(Clone)]
struct TurnCandidate {
    id: String,
    chat: String,
    state: String,
    attempt: i64,
    updated_at: String,
    queue: Option<QueueClaim>,
    step: Option<CanonStep>,
}

#[derive(Clone)]
struct QueuedRow {
    id: String,
    turn_id: Option<String>,
    updated_at: String,
    step: Option<CanonStep>,
}

#[derive(Default)]
struct Candidates {
    turns: Vec<TurnCandidate>,
    queued: HashMap<String, Vec<QueuedRow>>,
    paused: HashSet<String>,
    /// Archived chats keep their queue and pause rows for the unarchive decision.
    archived: HashSet<String>,
    hints: HashMap<String, String>,
    open_sessions: HashSet<String>,
    /// Queued schedule runs and held turn-starting posts, per chat.
    runs: HashMap<String, Vec<String>>,
    posts: HashMap<String, Vec<(String, String, Option<CanonStep>)>>,
}

#[derive(Default)]
struct Closed {
    turns: u64,
    queued: u64,
    queues: u64,
    /// Turns failed here, and Canon step rows (`true`) or posts failed here.
    failed_turns: Vec<String>,
    receipts: Vec<(String, bool)>,
}

/// One chat's share of the read.
struct ChatWork {
    chat: String,
    dead: Vec<TurnCandidate>,
    queued: Vec<QueuedRow>,
    runs: Vec<String>,
    posts: Vec<(String, String, Option<CanonStep>)>,
    paused: bool,
    archived: bool,
    /// A live turn still owns the chat's queue.
    live_chat: bool,
}

impl AppApplication {
    pub(crate) async fn repair_conversations_owned(
        &self,
    ) -> Result<Value, GatewayApplicationError> {
        let mut read = self.storage.read(candidates).await.map_err(app_error)?;
        let turn_ids = read.turns.iter().map(|turn| turn.id.clone()).collect();
        // The child pass reads its relations, then the live work both passes use.
        let children = self
            .dependencies
            .subsessions
            .repair_children(read.open_sessions.clone(), turn_ids)
            .await?;
        let mut live = self.live_turns(&read, &children.live).await?;
        let held = self.held_steps(&read).await?;
        // A step turn Canon keeps stays as it is, like a live turn.
        live.extend(
            held.iter()
                .filter(|id| read.turns.iter().any(|turn| &turn.id == *id))
                .cloned(),
        );
        let mut total = Closed::default();
        for work in chat_work(&mut read, &live) {
            let closed = self.close_chat_owned(work, &live, &held).await?;
            total.turns += closed.turns;
            total.queued += closed.queued;
            total.queues += closed.queues;
        }
        Ok(json!({
            "turns": total.turns,
            "children": children.failed + children.cancelled,
            "queued": total.queued,
            "queues": total.queues,
        }))
    }

    /// Closes one chat in one transaction, then sends Canon the receipts its
    /// existing terminal transitions send for the steps closed here.
    async fn close_chat_owned(
        &self,
        work: ChatWork,
        live: &HashSet<String>,
        held: &HashSet<String>,
    ) -> Result<Closed, GatewayApplicationError> {
        let (subscribers, clock) = (
            self.subscribers.clone(),
            self.dependencies.identity_clock.clone(),
        );
        let (live, held) = (live.clone(), held.clone());
        let closed = self
            .storage
            .execute(move |db| {
                let close = ChatClose {
                    work: &work,
                    live: &live,
                    held: &held,
                };
                close_chat(db, &subscribers, clock.as_ref(), &close)
            })
            .await
            .map_err(app_error)?;
        let canon = &self.dependencies.canon;
        for turn in &closed.failed_turns {
            crate::gateway::application::canon_queue::steps::turn_ended(
                &self.storage,
                canon,
                turn.clone(),
            )
            .await?;
        }
        for (id, queued) in &closed.receipts {
            crate::gateway::application::canon_queue::steps::delivery_failed(
                self,
                id.clone(),
                *queued,
            )
            .await?;
        }
        Ok(closed)
    }

    /// Candidates a runtime record, an open request, an accept→enqueue claim
    /// or an open delegation still moves forward.
    async fn live_turns(
        &self,
        read: &Candidates,
        live: &AppLiveWork,
    ) -> Result<HashSet<String>, GatewayApplicationError> {
        let now = self.dependencies.identity_clock.now_iso();
        let mut waiting: HashMap<String, HashSet<String>> = HashMap::new();
        let mut alive = HashSet::new();
        for turn in &read.turns {
            let hint = read.hints.get(&turn.chat);
            let held = match &turn.queue {
                Some(queue)
                    if queue.state == "dispatching" && !live.settled_turns.contains(&turn.id) =>
                {
                    // Open and unresumed approvals are already in live.turns.
                    // A past approval must not keep a turn alive after its settled record expires.
                    self.claim_held(
                        queue.lease_expires_at.as_deref(),
                        queue.claim_owner.as_deref(),
                        None,
                        &now,
                    )
                    .await?
                }
                _ => false,
            };
            let waits = match hint {
                Some(hint) => self
                    .waiting_turns(hint, &mut waiting)
                    .await?
                    .contains(&turn.id),
                None => false,
            };
            if live.turns.contains(&turn.id)
                || hint.is_some_and(|hint| live.sessions.contains(hint))
                || held
                || waits
            {
                alive.insert(turn.id.clone());
            }
        }
        Ok(alive)
    }

    /// Turns of a conversation suspended on delegation while it still has an
    /// open subtask after the child pass.
    async fn waiting_turns<'a>(
        &self,
        hint: &str,
        cache: &'a mut HashMap<String, HashSet<String>>,
    ) -> Result<&'a HashSet<String>, GatewayApplicationError> {
        if !cache.contains_key(hint) {
            let subsessions = &self.dependencies.subsessions;
            let waiting = subsessions
                .turns_waiting_on_delegation(hint.to_owned())
                .await?;
            let open = !waiting.is_empty()
                && !subsessions
                    .open_subtasks(vec![hint.to_owned()])
                    .await?
                    .is_empty();
            let turns = if open {
                waiting.into_iter().collect()
            } else {
                HashSet::new()
            };
            cache.insert(hint.to_owned(), turns);
        }
        Ok(&cache[hint])
    }
}

fn sql(error: rusqlite::Error) -> AppStorageError {
    AppStorageError::sqlite(error)
}

fn candidates(db: &Connection) -> Result<Candidates, AppStorageError> {
    let mut read = Candidates::default();
    let mut statement = db
        .prepare(&format!(
            "SELECT t.id,t.chat_id,t.state,t.attempt,t.updated_at,{STEP_COLUMNS} FROM turns t \
             LEFT JOIN app_initiated_messages i ON i.message_id=t.user_message_id AND i.kind='canon_step' \
             WHERE t.state NOT IN {TERMINAL}"
        ))
        .map_err(sql)?;
    let rows = statement
        .query_map([], |row| {
            Ok(TurnCandidate {
                id: row.get(0)?,
                chat: row.get(1)?,
                state: row.get(2)?,
                attempt: row.get(3)?,
                updated_at: row.get(4)?,
                queue: None,
                step: canon_step(row, 5)?,
            })
        })
        .map_err(sql)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sql)?;
    for mut turn in rows {
        turn.queue = queue_claim(db, &turn.chat, &turn.id)?;
        read.turns.push(turn);
    }
    let queued = db
        .prepare(&format!("SELECT q.id,q.chat_id,q.turn_id,q.updated_at,{STEP_COLUMNS} FROM session_queued_messages q {STEP_JOIN} WHERE q.state='queued' AND q.state IN ('queued','dispatching')"))
        .map_err(sql)?
        .query_map([], |row| Ok((row.get::<_, String>(1)?, QueuedRow { id: row.get(0)?, turn_id: row.get(2)?, updated_at: row.get(3)?, step: canon_step(row, 4)? })))
        .map_err(sql)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sql)?;
    for (chat, row) in queued {
        read.queued.entry(chat).or_default().push(row);
    }
    queue::read_held(db, &mut read)?;
    read.paused = db
        .prepare("SELECT chat_id FROM session_queue_pauses")
        .map_err(sql)?
        .query_map([], |row| row.get(0))
        .map_err(sql)?
        .collect::<Result<_, _>>()
        .map_err(sql)?;
    let chats = db
        .prepare("SELECT id,runtime_session_hint,archived FROM chats")
        .map_err(sql)?
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, bool>(2)?,
            ))
        })
        .map_err(sql)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sql)?;
    for (chat, hint, archived) in chats {
        // The runtime session each chat routes to, as `identity::runtime_hint` resolves it.
        let hint = hint.unwrap_or_else(|| app_session_hint(&chat));
        if archived {
            read.archived.insert(chat.clone());
        } else {
            read.open_sessions.insert(hint.clone());
        }
        read.hints.insert(chat, hint);
    }
    Ok(read)
}

/// The turn's own live queue row, as the cancel path finds it.
fn queue_claim(
    db: &Connection,
    chat: &str,
    turn: &str,
) -> Result<Option<QueueClaim>, AppStorageError> {
    db.query_row(
        &format!(
            "SELECT q.id,q.state,q.claim_id,q.claim_owner,q.lease_expires_at,{STEP_COLUMNS} \
         FROM session_queued_messages q {STEP_JOIN} WHERE q.chat_id=?1 AND q.turn_id=?2 \
         AND q.state IN ('queued','dispatching') ORDER BY q.rowid DESC LIMIT 1"
        ),
        params![chat, turn],
        |row| {
            Ok(QueueClaim {
                id: row.get(0)?,
                state: row.get(1)?,
                claim_id: row.get(2)?,
                claim_owner: row.get(3)?,
                lease_expires_at: row.get(4)?,
                step: canon_step(row, 5)?,
            })
        },
    )
    .optional()
    .map_err(sql)
}

/// Chats with dead turns, and open chats paused by a Stop.
fn chat_work(read: &mut Candidates, live: &HashSet<String>) -> Vec<ChatWork> {
    let mut chats: BTreeMap<String, Vec<TurnCandidate>> = BTreeMap::new();
    for turn in read.turns.iter().filter(|turn| !live.contains(&turn.id)) {
        chats
            .entry(turn.chat.clone())
            .or_default()
            .push(turn.clone());
    }
    for chat in read.paused.difference(&read.archived) {
        chats.entry(chat.clone()).or_default();
    }
    chats
        .into_iter()
        .map(|(chat, dead)| ChatWork {
            queued: read.queued.remove(&chat).unwrap_or_default(),
            runs: read.runs.remove(&chat).unwrap_or_default(),
            posts: read.posts.remove(&chat).unwrap_or_default(),
            paused: read.paused.contains(&chat),
            archived: read.archived.contains(&chat),
            live_chat: read
                .turns
                .iter()
                .any(|turn| turn.chat == chat && live.contains(&turn.id)),
            chat,
            dead,
        })
        .collect()
}

struct ChatClose<'a> {
    work: &'a ChatWork,
    live: &'a HashSet<String>,
    held: &'a HashSet<String>,
}

/// One chat in one transaction: dead turns, then its waiting work and pause.
/// An archived chat's rows, a chat a live turn still owns, and a held Canon
/// step's row stay as they are.
fn close_chat(
    db: &mut Connection,
    subscribers: &EventSubscribers,
    clock: &dyn AppIdentityClock,
    close: &ChatClose<'_>,
) -> Result<Closed, AppStorageError> {
    let tx = db.savepoint().map_err(sql)?;
    let (work, now) = (close.work, clock.now_iso());
    let chat = work.chat.as_str();
    let mut closed = Closed::default();
    for turn in &work.dead {
        let current: Option<(String, i64, String)> = tx
            .query_row(
                "SELECT state,attempt,updated_at FROM turns WHERE id=?1",
                [&turn.id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(sql)?;
        let queue = queue_claim(&tx, chat, &turn.id)?;
        // Anything that moved since the read (a retry, a claim) is not this repair's.
        if current != Some((turn.state.clone(), turn.attempt, turn.updated_at.clone()))
            || queue.as_ref().map(|q| &q.claim_id) != turn.queue.as_ref().map(|q| &q.claim_id)
        {
            continue;
        }
        fail_turn(&tx, subscribers, clock, chat, &turn.id, &now)?;
        closed.turns += 1;
        closed.failed_turns.push(turn.id.clone());
        if let Some(queue) = queue.filter(|q| !work.archived && !close.held.contains(&q.id))
            && queue::fail_queue_row(&tx, subscribers, chat, &queue.id, Some(&turn.id), &now)?
            && queue.state == "queued"
        {
            closed.queued += 1;
        }
    }
    if !work.archived && !work.live_chat && (work.paused || closed.turns > 0) {
        queue::close_waiting(&tx, subscribers, clock, close, &mut closed)?;
    }
    tx.commit().map_err(sql)?;
    Ok(closed)
}

/// Fails every open turn of `chat` and its queue row, for a clear that cannot wait longer.
pub(super) fn fail_open_turns(
    db: &Connection,
    subscribers: &EventSubscribers,
    clock: &dyn AppIdentityClock,
    chat: &str,
) -> Result<Vec<String>, AppStorageError> {
    let turns = db
        .prepare(&format!(
            "SELECT id FROM turns WHERE chat_id=?1 AND state NOT IN {TERMINAL}"
        ))
        .map_err(sql)?
        .query_map([chat], |row| row.get::<_, String>(0))
        .map_err(sql)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sql)?;
    let now = clock.now_iso();
    for turn in &turns {
        fail_turn(db, subscribers, clock, chat, turn, &now)?;
        if let Some(queue) = queue_claim(db, chat, turn)? {
            queue::fail_queue_row(db, subscribers, chat, &queue.id, Some(turn), &now)?;
        }
    }
    Ok(turns)
}

fn open_turn(db: &Connection, turn: &str) -> Result<bool, AppStorageError> {
    db.query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM turns WHERE id=?1 AND state NOT IN {TERMINAL})"),
        [turn],
        |row| row.get(0),
    )
    .map_err(sql)
}

/// Failed as interrupted: retryable by hand only.
fn fail_turn(
    db: &Connection,
    subscribers: &EventSubscribers,
    clock: &dyn AppIdentityClock,
    chat: &str,
    turn: &str,
    now: &str,
) -> Result<(), AppStorageError> {
    let ids = projection::ProjectionIds {
        event_id: format!("turn-event-{}", clock.new_uuid()),
        message_id: format!("message-{}", clock.new_uuid()),
    };
    let metadata =
        service::map(&json!({"safeErrorCode": super::super::retry::INTERRUPTED_TURN_CODE}))?;
    projection::project_failed(
        db,
        subscribers,
        chat,
        turn,
        projection::FailedProjection {
            metadata: &metadata,
            message: &Map::new(),
            retryable: true,
        },
        now,
        &ids,
    )
}
