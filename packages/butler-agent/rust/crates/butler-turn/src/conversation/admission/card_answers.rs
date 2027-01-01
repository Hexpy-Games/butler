//! The answers given on a turn's cards, kept in its history.
use serde_json::json;

use super::ConversationAdmissionTurn;
use crate::conversation::ConversationResult;
use crate::conversation::types::*;

const SOURCE_PREFIX: &str = "card-answer:";

/// One card's answer in the two forms a later turn can be given.
pub(crate) struct AnswerText {
    /// What the card showed and what the user answered.
    pub shown: String,
    /// The answer alone, for a turn whose own text is left out: positions and
    /// the typed text, never a title, eyebrow, label, description or id.
    pub answer_only: String,
}

impl ConversationMessage {
    /// Whether the message holds the answer given on a question card.
    pub fn is_card_answer(&self) -> bool {
        self.source_ref
            .as_deref()
            .is_some_and(|reference| reference.starts_with(SOURCE_PREFIX))
    }
}

impl ConversationAdmissionTurn {
    /// One message per card, apart from the user's, with the turn's origin.
    pub(crate) async fn admit_card_answers(
        &self,
        answers: Vec<(String, AnswerText)>,
    ) -> ConversationResult<()> {
        for (request_ref, answer) in answers {
            let reference = format!("{SOURCE_PREFIX}{request_ref}");
            let store = &self.input.store;
            if store
                .read_message_by_source_ref(&self.turn.session_id, &reference)
                .await?
                .is_some()
            {
                continue;
            }
            let origin = &self.input.origin;
            let part = MessagePartInput {
                kind: ConversationPartKind::Text,
                content_json: json!({"text":answer.shown,"answer_only":answer.answer_only}),
                tool_call_id: None,
                parent_tool_call_id: None,
                provider_shape: None,
                status: None,
            };
            store
                .append_hook_context_message(AppendMessageInput {
                    session_id: self.turn.session_id.clone(),
                    turn_id: Some(self.turn.id.clone()),
                    text: answer.shown,
                    message_id: None,
                    role: ConversationRole::Developer,
                    status: None,
                    visibility: Some(ConversationVisibility::Model),
                    provenance: None,
                    source_gateway: Some(self.input.envelope.transport.clone()),
                    source_ref: Some(reference),
                    origin_kind: Some(origin.kind),
                    origin_ref: origin.reference.clone(),
                    origin_reason: Some(origin.reason.clone()),
                    origin_version: Some(origin.version.clone()),
                    origin_evidence: Some(origin.evidence.clone()),
                    now: None,
                    parts: Some(vec![part]),
                })
                .await?;
        }
        Ok(())
    }
}
