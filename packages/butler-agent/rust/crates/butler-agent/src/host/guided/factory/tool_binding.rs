use super::*;
use crate::host::{GuidedToolBinding, TurnGuard};
use butler_turn::{
    btcc::{GuidedHookBinding, GuidedPhaseSelection, ModelRoundTool, SemanticTurn, TurnRecord},
    workspace::WorkspaceReference,
};

pub(super) struct Input<'a> {
    pub turn: &'a TurnRecord,
    pub semantic: &'a SemanticTurn,
    pub phase: &'a GuidedPhaseSelection,
    pub workspace: WorkspaceReference,
    pub workspace_path: PathBuf,
    pub authority_owner: String,
    pub open_asks: Arc<parking_lot::Mutex<crate::host::guided::prompt::open_asks::Reminders>>,
    pub surface: Vec<ModelRoundTool>,
    pub work_tools: GuidedWorkTools,
    pub activity: Arc<GuidedActivity>,
    pub hooks: Option<Arc<GuidedHookBinding>>,
    pub language: String,
    pub turn_guard: TurnGuard,
    pub trusted_user_message: String,
}

impl GuidedTurnFactoryAdapter {
    pub(super) async fn bind_tools(&self, input: Input<'_>) -> Result<Arc<GuidedTools>, BtccError> {
        let Input {
            turn,
            semantic,
            phase,
            ref workspace,
            ..
        } = input;
        let policy = &phase.execution_policy;
        Ok(Arc::new(GuidedTools::new(
            self.capabilities.clone(),
            self.command.clone(),
            self.tool_artifacts.clone(),
            self.effect_service(),
            self.effects.clone(),
            self.preparation.authority.clone(),
            self.file_effects(workspace, phase),
            self.memory_query.clone(),
            self.memory_recall.clone(),
            self.memory_writes.clone(),
            self.conversation_reference.clone(),
            self.conversation_tools.clone(),
            self.project_tools.clone(),
            input.work_tools,
            input.activity,
            self.preparation.journal.clone(),
            self.preparation.catalog.clone(),
            self.subsessions.clone(),
            self.work_streams.clone(),
            self.mcp_client.clone(),
            self.verified_image_payload.clone(),
            self.profile.clone(),
            self.monitoring.clone(),
            self.attachment_context.clone(),
            self.session_worktrees.clone(),
            web_session(&self.web_access, turn, phase),
            self.app_endpoint.clone(),
            semantic.authority.as_ref(),
            GuidedToolBinding {
                response_language: input.language,
                permission_config: self.permission_config().await,
                turn_id: turn.turn_id.clone(),
                open_asks: input.open_asks,
                app_session_id: app_session_id(&turn.context),
                access_mode: policy.access_mode.clone(),
                ledger_tracking: policy.tracking_mode == "ledger"
                    && policy.project_id.is_some(),
                plan_mode: plan_mode(turn, &policy.role),
                owner_session_id: input.authority_owner,
                source_session_id: turn.session_id.clone(),
                model_ref: format!("{}/{}", semantic.model.provider, semantic.model.model),
                reasoning_effort: reasoning_text(&semantic.model.reasoning_effort)?,
                authority_request_ref: semantic.context.authority_request_ref.clone(),
                authority_source_call_id: semantic
                    .authority
                    .as_ref()
                    .map(|cursor| cursor.call_id.clone()),
                turn_guard: input.turn_guard,
                hooks: input.hooks,
                current_user_message: turn.original_message.clone(),
                trusted_user_message: input.trusted_user_message,
                memory: memory_binding(turn, phase),
                project_id: policy.project_id.clone(),
                project_folder: project_folder(workspace, phase),
                project_sources: project_sources(&turn.context),
                attachment_ids: crate::host::guided::attachment_files::turn_ids(&turn.context),
                visible_names: input.surface.iter().map(|t| t.name.clone()).collect(),
                authorized_names: phase.authorized_names.iter().cloned().collect(),
                required_names: policy.required_tools.iter().cloned().collect(),
                surface: input.surface,
                workspace_reference: Some(input.workspace),
                workspace_path: input.workspace_path,
                butler_data: self.butler_data.clone(),
                protected_ledger_roots: self.protected_ledger_roots.clone(),
                allowed_tools_and_effects: None,
                mutation_scope: policy.worker_mutation_scope().map(<[String]>::to_vec),
                installation_root: Some(self.installation_root.clone()),
            },
        )?))
    }
}
