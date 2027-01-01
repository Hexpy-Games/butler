//! The answers given on the cards of one turn.
use rusqlite::{Connection, params};

use crate::btcc::authority::questions::{UserQuestionResponse, UserQuestions, answer_text};
use crate::btcc::storage::{BtccRepositories, StorageCode, StorageError, StorageResult};
use crate::btcc::{BtccError, PortFuture};
use crate::conversation::AnswerText;

/// In answer order. `updated_at` is the answer time: what touches it later
/// applies only to allowed decisions and deferred questions.
fn turn_answers(db: &Connection, turn_id: &str) -> StorageResult<Vec<(String, AnswerText)>> {
    let mut statement = db
        .prepare_cached(
            "SELECT request_ref, normalized_input_json, private_alternative_input
             FROM btcc_authority_requests INDEXED BY idx_btcc_authority_typed
             WHERE source_turn_id=?1 AND private_alternative_input IS NOT NULL
             AND capability='ask_user' AND decision='modified' ORDER BY updated_at, rowid",
        )
        .map_err(StorageError::sqlite)?;
    let rows = statement
        .query_map(params![turn_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(StorageError::sqlite)?;
    let mut answered = Vec::new();
    for row in rows {
        let (request_ref, questions, response) = row.map_err(StorageError::sqlite)?;
        let Ok(UserQuestionResponse::Answered { answers }) = serde_json::from_str(&response) else {
            continue;
        };
        let questions: UserQuestions = serde_json::from_str(&questions).map_err(|error| {
            StorageError::new(StorageCode::CanonicalJson, "authority_request_corrupt")
                .with_source(error)
        })?;
        answered.push((request_ref, answer_text(&questions, &answers)));
    }
    Ok(answered)
}

impl BtccRepositories {
    pub(crate) fn turn_answers(
        &self,
        turn_id: String,
    ) -> PortFuture<'_, Vec<(String, AnswerText)>> {
        Box::pin(async move {
            self.storage
                .read(move |db| turn_answers(db, &turn_id))
                .await
                .map_err(BtccError::from)
        })
    }
}
