use super::ConversationRole::{Assistant, User};
use super::{
    AgentConversationStore, AppendMessageInput, BeginTurnInput, ConversationError,
    ConversationOriginKind, ConversationProvenance, ConversationResult, FinalizeTurnInput,
    conversation_session_id_for_durable_session, messages, turns,
};

/// A turn supplied by an imported conversation, with its original times.
#[derive(Clone)]
pub struct OutsideTurn {
    pub id: String,
    pub user: String,
    pub assistant: String,
    pub started_at: String,
    pub completed_at: String,
}

impl AgentConversationStore {
    /// Writes a caller-sized batch of imported turns in one transaction.
    pub async fn import_outside_turns(
        &self,
        external_session_id: String,
        batch: Vec<OutsideTurn>,
    ) -> ConversationResult<()> {
        let session_id = conversation_session_id_for_durable_session(&external_session_id);
        let clock = self.identity_clock().clone();
        self.execute(move |db| {
            let tx = db.transaction().map_err(ConversationError::sqlite)?;
            for turn in batch {
                if turns::get_turn(&tx, &turn.id)?.is_some() {
                    continue;
                }
                turns::begin_in_transaction(
                    &tx,
                    clock.as_ref(),
                    BeginTurnInput {
                        gateway: "app".into(),
                        external_session_id: external_session_id.clone(),
                        session_id: None,
                        workspace_id: None,
                        project_id: None,
                        actor: "user".into(),
                        request_id: None,
                        turn_id: None,
                        now: None,
                    },
                    &session_id,
                    turn.id.clone(),
                    &turn.started_at,
                )?;
                for (side, role, text, at) in [
                    ("user", User, turn.user, &turn.started_at),
                    ("assistant", Assistant, turn.assistant, &turn.completed_at),
                ] {
                    if !text.is_empty() {
                        messages::append_in_transaction(
                            &tx,
                            clock.as_ref(),
                            AppendMessageInput {
                                session_id: session_id.clone(),
                                turn_id: Some(turn.id.clone()),
                                text,
                                message_id: Some(format!("{}:{side}", turn.id)),
                                role,
                                status: None,
                                visibility: None,
                                provenance: Some(ConversationProvenance::Imported),
                                source_gateway: Some("app".into()),
                                source_ref: None,
                                origin_kind: Some(ConversationOriginKind::Connector),
                                origin_ref: None,
                                origin_reason: Some("agent_import".into()),
                                origin_version: Some("conversation-origin-v1".into()),
                                origin_evidence: None,
                                now: None,
                                parts: None,
                            },
                            at,
                        )?;
                    }
                }
                turns::finalize_in_transaction(
                    &tx,
                    clock.as_ref(),
                    FinalizeTurnInput {
                        turn_id: turn.id,
                        status: None,
                        completed_at: None,
                        outcome_capsule: None,
                    },
                    &turn.completed_at,
                )?;
            }
            tx.commit().map_err(ConversationError::sqlite)
        })
        .await
    }
}
