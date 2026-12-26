use std::{collections::HashSet, error::Error, path::Path};

use butler_memory::cognition::scope_key;
use butler_turn::conversation::{
    ConversationSourceReader, conversation_store_path, decode_message_scalars,
};
use chrono::DateTime;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use sha2::{Digest, Sha256};

use crate::host::HostError;

use super::{DayRange, tools};

pub(super) struct Chat {
    pub scope: String,
    pub conversation: String,
    pub request_id: String,
    pub request: String,
    pub answer: String,
    pub next: Option<(String, String)>,
    pub calls: Vec<tools::Call>,
    pub rounds: u64,
    pub duration_ms: u64,
}

struct Request {
    id: String,
    session: String,
    turn: String,
    seq: i64,
    started_at: String,
    project: Option<String>,
}

struct ChatTurns {
    ids: Vec<String>,
    end: String,
    next: Option<String>,
}

/// The finished user-typed chats of this day.
pub(super) fn chats(data_root: &Path, day: &DayRange) -> Result<Vec<Chat>, HostError> {
    let path = conversation_store_path(data_root);
    if !path.try_exists().map_err(failure)? {
        return Ok(Vec::new());
    }
    let reader = ConversationSourceReader::open(&path).map_err(failure)?;
    let db = butler_platform::sqlite::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(failure)?;
    let btcc = tools::open(data_root)?;
    let mut chats = Vec::new();
    for request in requests(&db, day)? {
        if let Some(btcc) = &btcc
            && tools::excluded(btcc, &request.turn)?
        {
            continue;
        }
        let Some(scope) = scope_key(request.project.as_deref()) else {
            butler_core::diagnostic!("[feedback] scope skipped");
            continue;
        };
        let turns = chat_turns(&db, &request.session, request.seq, &request.turn)?;
        let next = turns
            .next
            .map(|id| {
                let text = message_text(&reader, &id)?.chars().take(4000).collect();
                Ok::<_, HostError>((id, text))
            })
            .transpose()?;
        let duration_ms = DateTime::parse_from_rfc3339(&turns.end)
            .and_then(|end| {
                DateTime::parse_from_rfc3339(&request.started_at).map(|start| {
                    u64::try_from((end - start).num_milliseconds()).unwrap_or_default()
                })
            })
            .unwrap_or_default();
        let mut calls = Vec::new();
        let mut rounds = 0;
        if let Some(btcc) = &btcc {
            for turn in &turns.ids {
                calls.extend(tools::calls(btcc, turn)?);
                rounds += tools::rounds(btcc, turn)?;
            }
        }
        let digest = Sha256::digest(request.session.as_bytes());
        let hex: String = digest
            .iter()
            .take(5)
            .map(|byte| format!("{byte:02x}"))
            .collect::<Vec<_>>()
            .concat();
        chats.push(Chat {
            scope,
            conversation: format!("c-{hex}"),
            request: message_text(&reader, &request.id)?
                .chars()
                .take(4000)
                .collect(),
            request_id: request.id,
            answer: answer(&db, &reader, &turns.ids)?
                .chars()
                .take(2000)
                .collect(),
            next,
            calls,
            rounds,
            duration_ms,
        });
    }
    reader.close().map_err(failure)?;
    Ok(chats)
}

/// The ids among `ids` whose message is still in the conversation store.
pub(super) fn existing_messages(
    data_root: &Path,
    ids: &[String],
) -> Result<HashSet<String>, HostError> {
    let path = conversation_store_path(data_root);
    if !path.try_exists().map_err(failure)? {
        return Ok(HashSet::new());
    }
    let ids = serde_json::to_string(ids).map_err(failure)?;
    butler_platform::sqlite::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(failure)?
        .prepare(
            "SELECT id FROM conversation_messages WHERE id IN (SELECT value FROM json_each(?1))",
        )
        .map_err(failure)?
        .query_map([ids], |row| row.get(0))
        .map_err(failure)?
        .collect::<Result<_, _>>()
        .map_err(failure)
}

fn requests(db: &Connection, day: &DayRange) -> Result<Vec<Request>, HostError> {
    let mut stmt = db
        .prepare(
            "SELECT m.id, m.session_id, m.turn_id, t.seq, t.started_at, s.project_id
         FROM conversation_messages m
         JOIN conversation_turns t ON t.id = m.turn_id
         JOIN conversation_sessions s ON s.id = m.session_id
         WHERE m.role = 'user' AND m.origin_kind = 'user_input'
           AND s.status != 'deleted'
           AND m.created_at >= ?1 AND m.created_at < ?2
           AND t.completed_at IS NOT NULL
         ORDER BY m.session_id, t.seq, m.seq",
        )
        .map_err(failure)?;
    let mut seen = HashSet::new();
    let mut requests = Vec::new();
    let rows = stmt
        .query_map(params![day.from, day.to], |row| {
            Ok(Request {
                id: row.get(0)?,
                session: row.get(1)?,
                turn: row.get(2)?,
                seq: row.get(3)?,
                started_at: row.get(4)?,
                project: row.get(5)?,
            })
        })
        .map_err(failure)?;
    for row in rows {
        let request = row.map_err(failure)?;
        if seen.insert(request.turn.clone()) {
            requests.push(request);
        }
    }
    Ok(requests)
}

fn chat_turns(
    db: &Connection,
    session: &str,
    seq: i64,
    turn: &str,
) -> Result<ChatTurns, HostError> {
    let end = db
        .query_row(
            "SELECT completed_at FROM conversation_turns WHERE id = ?1",
            [turn],
            |row| row.get(0),
        )
        .map_err(failure)?;
    let mut turns = ChatTurns {
        ids: vec![turn.into()],
        end,
        next: None,
    };
    let mut stmt = db.prepare(
        "SELECT t.id, t.completed_at,
           (SELECT m.id FROM conversation_messages m WHERE m.turn_id = t.id AND m.role = 'user' ORDER BY m.seq LIMIT 1),
           (SELECT m.origin_kind FROM conversation_messages m WHERE m.turn_id = t.id AND m.role = 'user' ORDER BY m.seq LIMIT 1)
         FROM conversation_turns t
         WHERE t.session_id = ?1 AND t.seq > ?2
         ORDER BY t.seq LIMIT 20",
    ).map_err(failure)?;
    let mut rows = stmt.query(params![session, seq]).map_err(failure)?;
    while let Some(row) = rows.next().map_err(failure)? {
        let origin: Option<String> = row.get(3).map_err(failure)?;
        match origin.as_deref() {
            Some("internal_control") => {
                turns.ids.push(row.get(0).map_err(failure)?);
                if let Some(end) = row.get(1).map_err(failure)? {
                    turns.end = end;
                }
            }
            Some("user_input") => {
                turns.next = row.get(2).map_err(failure)?;
                break;
            }
            _ => break,
        }
    }
    Ok(turns)
}

fn answer(
    db: &Connection,
    reader: &ConversationSourceReader,
    turns: &[String],
) -> Result<String, HostError> {
    let mut stmt = db
        .prepare(
            "SELECT id FROM conversation_messages
         WHERE turn_id = ?1 AND role = 'assistant' AND origin_kind = 'assistant_public'
         ORDER BY seq DESC LIMIT 1",
        )
        .map_err(failure)?;
    for turn in turns.iter().rev() {
        let id: Option<String> = stmt
            .query_row([turn], |row| row.get(0))
            .optional()
            .map_err(failure)?;
        if let Some(id) = id {
            return message_text(reader, &id);
        }
    }
    Ok(String::new())
}

fn message_text(reader: &ConversationSourceReader, id: &str) -> Result<String, HostError> {
    let message = reader
        .read_message(id)
        .map_err(failure)?
        .ok_or("feedback_collect_failed")?;
    Ok(decode_message_scalars(&message)
        .iter()
        .filter(|scalar| scalar.pointer == "/text")
        .map(|scalar| scalar.text)
        .collect::<Vec<_>>()
        .join("\n"))
}

fn failure(error: impl Error + Send + Sync + 'static) -> HostError {
    HostError::new("feedback_collect_failed").with_source(error)
}
