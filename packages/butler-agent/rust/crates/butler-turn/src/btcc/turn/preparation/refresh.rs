//! New prompt copies for a stored turn that continues after a purge dropped its own.

use serde::Deserialize;
use serde_json::Value;

use super::{ContextAssembly, DefaultTurnPreparation, context, object, subsession};
use crate::btcc::{
    AttachmentRef, BtccCode, BtccError, SuspensionReason, TurnRecord, TurnRequest,
    TurnSemanticState,
};
use crate::workspace::StoredSessionBinding;

impl DefaultTurnPreparation {
    /// Renews the user and project copies from what memory, rules and the
    /// profile say now. Nothing changes for a turn that still has its copies.
    pub(super) async fn refresh_copies(
        &self,
        turn: &TurnRecord,
        request: &TurnRequest,
    ) -> Result<(), BtccError> {
        // Only such a turn asks the model again.
        if turn.semantic_state != TurnSemanticState::Admitted
            || turn.suspension == Some(SuspensionReason::WaitingForWorker)
        {
            return Ok(());
        }
        let blank = turn
            .authority_continuation
            .as_ref()
            .and_then(|stored| stored.messages.first())
            .is_some_and(|prompt| prompt.content.is_empty());
        if !blank
            && !self
                .repositories
                .context_documents_missing(turn.turn_id.clone())
                .await?
        {
            return Ok(());
        }
        let (assembly, binding) = self.current_sections(turn, request).await?;
        let project = turn.context.get("projectRef").and_then(Value::as_str);
        let user = turn
            .context
            .get("userRef")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let refs =
            context::persist_sections(&self.repositories, &assembly, &binding, user, project)
                .await?;
        self.repositories
            .replace_shared_references(
                turn.turn_id.clone(),
                vec![
                    ("profileRefs", refs.profile),
                    ("recentFeedbackRefs", refs.feedback),
                    ("mandatoryHotCacheRefs", refs.mandatory),
                    ("optionalHotCacheRefs", refs.optional),
                ],
                context::rule_snapshot(&assembly).cloned(),
            )
            .await
    }

    /// The user and project sections as they are now, in the scope the turn was admitted with.
    async fn current_sections(
        &self,
        turn: &TurnRecord,
        request: &TurnRequest,
    ) -> Result<(ContextAssembly, StoredSessionBinding), BtccError> {
        let policy = object(turn.context.get("executionPolicy"));
        let project = turn.context.get("projectRef").and_then(Value::as_str);
        let mut binding = self
            .inherited_binding(self.stored_binding(&turn.session_id).await?)
            .await?;
        // The documents must keep the scope the turn was admitted with.
        binding.project_id = project.map(str::to_owned);
        if let Some(workspace) = policy.get("workspacePath").and_then(Value::as_str) {
            binding.workspace_path = workspace.into();
        }
        // A resume names the turn only; its attachments are in the stored context.
        let mut request = request.clone();
        request.message.attachments = turn
            .context
            .get("attachments")
            .map(Vec::<AttachmentRef>::deserialize)
            .transpose()
            .map_err(|error| {
                BtccError::detected(BtccCode::ContextInvalid, "BTCC context is invalid")
                    .with_source(error)
            })?
            .unwrap_or_default();
        let memory = policy
            .get("turnOptions")
            .and_then(|options| options.get("memory"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let mut assembly = self
            .build_assembly(
                &request,
                &binding,
                subsession::read(&binding)?.as_ref(),
                memory,
            )
            .await?;
        for region in [
            &mut assembly.static_context,
            &mut assembly.live_configuration,
            &mut assembly.runtime_state,
            &mut assembly.working_context,
            &mut assembly.retrieved_context,
        ] {
            region.retain(|section| section.scope_kind != "session");
        }
        Ok((assembly, binding))
    }
}
