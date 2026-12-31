//! Removes permanently deleted conversations, and only those whose every
//! binding belongs to the deleted sessions.
use butler_platform::fs_space;
use butler_platform::sqlite::{self, retry_truncate_wal, secure_delete, truncate_wal};
use rusqlite::{Connection, OptionalExtension, Transaction, params_from_iter};
use tokio_util::sync::CancellationToken;

use super::{
    AgentConversationStore, ConversationCode, ConversationError, ConversationResult,
    codec::bump_public_revision, conversation_session_id_for_durable_session,
};

/// The identities the conversation store holds for a set of runtime sessions.
#[derive(Clone, Debug, Default)]
pub struct ConversationPurgeKeys {
    pub conversations: Vec<String>,
    pub messages: Vec<String>,
    pub turns: Vec<String>,
}

/// Rows of a conversation, children first. The session row takes the rest.
const TABLES: [(&str, &str); 6] = [
    ("conversation_messages", "session_id"),
    ("conversation_turns", "session_id"),
    ("conversation_summaries", "session_id"),
    ("conversation_tool_steps", "session_id"),
    ("conversation_turn_outcomes", "session_id"),
    ("conversation_projection_outbox", "conversation_session_id"),
];

impl AgentConversationStore {
    /// Reads what is stored for these sessions. Fails when another session is
    /// also bound to one of their conversations.
    pub async fn purge_keys(
        &self,
        sessions: Vec<String>,
    ) -> Result<ConversationPurgeKeys, ConversationError> {
        self.execute(move |db| {
            let conversations = conversations_of(db, &sessions)?;
            let owned = json(&conversations)?;
            let keyed = |table: &str| {
                column(
                    db,
                    &format!(
                        "SELECT id FROM {table} \
                         WHERE session_id IN (SELECT value FROM json_each(?1))"
                    ),
                    &owned,
                )
            };
            Ok(ConversationPurgeKeys {
                messages: keyed("conversation_messages")?,
                turns: keyed("conversation_turns")?,
                conversations,
            })
        })
        .await
    }

    /// Marks what is stored for these sessions as deleted, so that no reader
    /// shows it while it still waits for its removal. Returns their
    /// conversation ids.
    pub async fn mark_deleted(
        &self,
        sessions: Vec<String>,
    ) -> Result<Vec<String>, ConversationError> {
        self.execute(move |db| {
            let tx = db.transaction().map_err(ConversationError::sqlite)?;
            let conversations = conversations_of(&tx, &sessions)?;
            let owned = json(&conversations)?;
            let changed = tx
                .execute(
                    "UPDATE conversation_sessions SET status='deleted' \
                     WHERE status!='deleted' AND id IN (SELECT value FROM json_each(?1))",
                    [owned],
                )
                .map_err(ConversationError::sqlite)?;
            if changed > 0 {
                bump_public_revision(&tx)?;
            }
            tx.commit().map_err(ConversationError::sqlite)?;
            Ok(conversations)
        })
        .await
    }

    /// Removes exactly these conversations of exactly these sessions.
    pub async fn purge_conversations(
        &self,
        conversations: Vec<String>,
        sessions: Vec<String>,
    ) -> Result<(), ConversationError> {
        let conversations = json(&conversations)?;
        let sessions = json(&sessions)?;
        for (table, key) in TABLES {
            let sql = format!(
                "DELETE FROM {table} WHERE rowid IN (SELECT rowid FROM {table} \
                 WHERE {key} IN (SELECT value FROM json_each(?1)) LIMIT 256)"
            );
            loop {
                let sql = sql.clone();
                let changed = self
                    .erasing(&conversations, &sessions, move |tx, ids| {
                        tx.execute(&sql, [ids]).map_err(ConversationError::sqlite)
                    })
                    .await?;
                if changed == 0 {
                    break;
                }
            }
        }
        self.erasing(&conversations, &sessions, |tx, ids| {
            let removed = tx
                .execute(
                    "DELETE FROM conversation_sessions \
                     WHERE id IN (SELECT value FROM json_each(?1))",
                    [ids],
                )
                .map_err(ConversationError::sqlite)?;
            if removed > 0 {
                bump_public_revision(tx)?;
            }
            Ok(removed)
        })
        .await?;
        self.empty_wal().await
    }

    /// Rewrites the file once, see [`sqlite::rewrite`]. False when `hold` cannot keep replies waiting.
    pub async fn rewrite<H: Send>(
        &self,
        hold: impl Fn() -> Option<H> + Send,
        stop: &CancellationToken,
    ) -> Result<bool, ConversationError> {
        if self
            .execute(|db| sqlite::is_rewritten(db).map_err(ConversationError::sqlite))
            .await?
        {
            return Ok(true);
        }
        let Some(held) = hold() else {
            return Ok(false);
        };
        let stopped = stop.clone();
        let path = self
            .execute(move |db| {
                sqlite::rewrite(
                    db.path().unwrap_or_default(),
                    fs_space::available_bytes,
                    &stopped,
                )
                .map_err(ConversationError::sqlite)
            })
            .await?;
        // The first write may copy the log itself: no reply runs until that is over.
        let copied = sqlite::copy_back(path, stop)
            .await
            .map_err(ConversationError::sqlite)?;
        drop(held);
        if copied {
            self.empty_wal().await?;
        }
        Ok(true)
    }

    /// Empties the write-ahead log, unless other connections keep reading it.
    pub async fn empty_wal(&self) -> Result<(), ConversationError> {
        let emptied = retry_truncate_wal(|| {
            self.execute(|db| truncate_wal(db).map_err(ConversationError::sqlite))
        })
        .await?;
        if !emptied {
            tracing::debug!("The conversation store WAL is left for a later checkpoint");
        }
        Ok(())
    }

    /// One short transaction under `secure_delete`, after the binding check.
    async fn erasing(
        &self,
        conversations: &str,
        sessions: &str,
        work: impl FnOnce(&Transaction<'_>, &str) -> ConversationResult<usize> + Send + 'static,
    ) -> ConversationResult<usize> {
        let (conversations, sessions) = (conversations.to_owned(), sessions.to_owned());
        self.execute(move |db| {
            secure_delete(db, ConversationError::sqlite, |db| {
                let tx = db.transaction().map_err(ConversationError::sqlite)?;
                ensure_owned(&tx, &conversations, &sessions)?;
                let changed = work(&tx, &conversations)?;
                tx.commit().map_err(ConversationError::sqlite)?;
                Ok(changed)
            })
        })
        .await
    }
}

/// The conversations of these sessions. Fails when another session is also bound
/// to one of them.
fn conversations_of(db: &Connection, sessions: &[String]) -> ConversationResult<Vec<String>> {
    let ids = json(sessions)?;
    let mut conversations = column(
        db,
        "SELECT DISTINCT conversation_session_id FROM conversation_bindings \
         WHERE external_session_id IN (SELECT value FROM json_each(?1))",
        &ids,
    )?;
    for session in sessions {
        let durable = conversation_session_id_for_durable_session(session);
        let stored: Option<String> = db
            .query_row(
                "SELECT id FROM conversation_sessions WHERE id=?1",
                [&durable],
                |row| row.get(0),
            )
            .optional()
            .map_err(ConversationError::sqlite)?;
        if stored.is_some() && !conversations.contains(&durable) {
            conversations.push(durable);
        }
    }
    ensure_owned(db, &json(&conversations)?, &ids)?;
    Ok(conversations)
}

fn ensure_owned(db: &Connection, conversations: &str, sessions: &str) -> ConversationResult<()> {
    let shared: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM conversation_bindings \
             WHERE conversation_session_id IN (SELECT value FROM json_each(?1)) \
             AND external_session_id NOT IN (SELECT value FROM json_each(?2)))",
            [conversations, sessions],
            |row| row.get(0),
        )
        .map_err(ConversationError::sqlite)?;
    if shared {
        return Err(ConversationError::new(
            ConversationCode::ConversationPurgeOwnedElsewhere,
            "A conversation of the deleted sessions is bound to another session",
        ));
    }
    Ok(())
}

fn column(db: &Connection, sql: &str, ids: &str) -> ConversationResult<Vec<String>> {
    db.prepare(sql)
        .map_err(ConversationError::sqlite)?
        .query_map(params_from_iter([ids]), |row| row.get(0))
        .map_err(ConversationError::sqlite)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(ConversationError::sqlite)
}

fn json(values: &[String]) -> ConversationResult<String> {
    serde_json::to_string(values).map_err(|error| {
        ConversationError::new(ConversationCode::ConversationJsonError, error.to_string())
    })
}
