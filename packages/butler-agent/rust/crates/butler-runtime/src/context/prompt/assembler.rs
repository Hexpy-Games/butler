use crate::context::{ContextConversation, ContextResult, RecentConversationInput};
use butler_turn::btcc::{
    AdmissionContextPort, BtccError, ContextAssembly, PortFuture, TurnRequest,
};
use butler_turn::workspace::StoredSessionBinding;

use super::{PromptDependencies, PromptEnvironment, PromptPaths, SharedAssemblyInput};

pub struct PromptAssembler {
    pub(super) paths: PromptPaths,
    pub(super) environment: PromptEnvironment,
    pub(super) dependencies: PromptDependencies,
    conversation: ContextConversation,
    pub(super) project_instructions: super::project_instructions::SnapshotCache,
}

impl PromptAssembler {
    pub fn new(
        paths: PromptPaths,
        environment: PromptEnvironment,
        dependencies: PromptDependencies,
        conversation: ContextConversation,
    ) -> Self {
        Self {
            paths,
            environment,
            dependencies,
            conversation,
            project_instructions: Default::default(),
        }
    }

    pub(crate) async fn build_butler_context_assembly(
        &self,
        request: &TurnRequest,
        binding: &StoredSessionBinding,
    ) -> ContextResult<ContextAssembly> {
        let mut assembly = self.runtime_assembly(binding, request).await?;
        if butler_turn::btcc::turn_options(request).is_some_and(|options| !options.memory) {
            for region in [
                &mut assembly.static_context,
                &mut assembly.live_configuration,
                &mut assembly.runtime_state,
                &mut assembly.working_context,
                &mut assembly.retrieved_context,
                &mut assembly.current_input,
            ] {
                region.retain(|section| !super::sections::is_memory_section(section));
            }
        }
        Ok(assembly)
    }

    pub(crate) async fn build_steward_context_assembly(
        &self,
        request: &TurnRequest,
        binding: &StoredSessionBinding,
    ) -> ContextResult<ContextAssembly> {
        self.shared_assembly(SharedAssemblyInput {
            binding,
            request,
            role_configuration: Vec::new(),
        })
        .await
    }
}

impl AdmissionContextPort for PromptAssembler {
    fn build_butler<'a>(
        &'a self,
        request: &'a TurnRequest,
        binding: &'a StoredSessionBinding,
    ) -> PortFuture<'a, ContextAssembly> {
        Box::pin(async move {
            self.build_butler_context_assembly(request, binding)
                .await
                .map_err(BtccError::from)
        })
    }

    fn build_steward<'a>(
        &'a self,
        request: &'a TurnRequest,
        binding: &'a StoredSessionBinding,
    ) -> PortFuture<'a, ContextAssembly> {
        Box::pin(async move {
            self.build_steward_context_assembly(request, binding)
                .await
                .map_err(BtccError::from)
        })
    }

    fn include_recent<'a>(
        &'a self,
        request: &'a TurnRequest,
        binding: &'a StoredSessionBinding,
        assembly: ContextAssembly,
    ) -> PortFuture<'a, ContextAssembly> {
        Box::pin(async move {
            crate::context::include_recent_context(
                &self.conversation,
                RecentConversationInput {
                    transport: &request.transport,
                    runtime_session_id: &request.session_id,
                    model_ref: Some(&binding.model_ref),
                    event_id: Some(&request.event_id),
                    cognition: Some(self.dependencies.cognition.as_ref()),
                },
                assembly,
            )
            .await
            .map_err(BtccError::from)
        })
    }
}
