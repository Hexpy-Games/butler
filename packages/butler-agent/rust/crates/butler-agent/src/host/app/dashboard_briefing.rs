//! App project briefing model calls through the existing process Models owner.

use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use butler_gateway::gateway::{
    AppProjectDashboardBriefingPort, AppProjectDashboardBriefingPrompt, ApplicationFuture,
    GatewayApplicationError,
};
use butler_models::models::{
    ModelCatalog, ModelConfiguration, ModelProvider, PromptUsageAttribution,
    ProviderPromptLifecycle, ProviderPromptPort, ProviderPromptRequest, ReasoningEffort,
    TokenEstimateInput,
};

pub(crate) struct AppDashboardBriefing {
    catalog: Arc<ModelCatalog>,
    configuration: Arc<ModelConfiguration>,
    provider: Arc<ModelProvider>,
    data_root: String,
    rules: Arc<butler_memory::cognition::RememberedRuleOwner>,
}

impl AppDashboardBriefing {
    pub(crate) fn new(runtime: &crate::host::AgentRuntime, data_root: &std::path::Path) -> Self {
        let models = &runtime.models;
        Self {
            catalog: models.catalog.clone(),
            configuration: models.configuration.clone(),
            provider: models.provider.clone(),
            data_root: data_root.to_string_lossy().into_owned(),
            rules: runtime.memory_writes.clone(),
        }
    }
}

impl butler_gateway::gateway::AppBriefingPort for AppDashboardBriefing {
    fn context(&self) -> ApplicationFuture<serde_json::Value> {
        let data = std::path::PathBuf::from(&self.data_root);
        let rules = self.rules.clone();
        Box::pin(async move {
            let (_, persona) = tokio::task::spawn_blocking(move || {
                butler_memory::profile::active_briefing_persona(&data)
            })
            .await
            .map_err(GatewayApplicationError::internal_from)?;
            let standing: Vec<_> = rules
                .list()
                .await
                .map_err(GatewayApplicationError::internal_from)?
                .into_iter()
                .map(|rule| rule.text)
                .collect();
            Ok(serde_json::json!({"persona":persona,"standing_instructions":standing}))
        })
    }
}

impl AppProjectDashboardBriefingPort for AppDashboardBriefing {
    fn estimate_tokens(&self, model_ref: String, text: String) -> ApplicationFuture<f64> {
        let catalog = self.catalog.clone();
        let configuration = self.configuration.clone();
        Box::pin(async move {
            let metadata = configuration
                .read_metadata()
                .await
                .map_err(GatewayApplicationError::internal_from)?;
            catalog
                .estimate_tokens(
                    &metadata.catalog,
                    TokenEstimateInput::Text(&text),
                    Some(&model_ref),
                )
                .map(|result| result.tokens)
                .map_err(GatewayApplicationError::internal_from)
        })
    }

    fn generate(
        &self,
        prompt: AppProjectDashboardBriefingPrompt,
        cancellation: CancellationToken,
    ) -> ApplicationFuture<String> {
        let provider = self.provider.clone();
        let data_root = self.data_root.clone();
        Box::pin(async move {
            let reasoning_effort = parse_effort(&prompt.reasoning_effort)?;
            let attribution = PromptUsageAttribution {
                root_session_id: None,
                role: None,
                turn_id: None,
                phase: Some(&prompt.usage_phase),
                round_index: None,
                reasoning_effort: Some(&reasoning_effort),
                requested_output_tokens: prompt.requested_output_tokens.map(|tokens| tokens as f64),
                budget_state: None,
                budget_state_source: None,
                prompt_sections: None,
            };
            provider
                .run_prompt(
                    ProviderPromptRequest {
                        prompt: &prompt.prompt,
                        model: Some(&prompt.model),
                        reasoning_effort: Some(&reasoning_effort),
                        instructions: Some(&prompt.instructions),
                        response_format: None,
                        cache_scope: Some(&prompt.cache_scope),
                        cache_boundary: None,
                        cancellation,
                        attachments: &[],
                        butler_data: Some(&data_root),
                        usage_attribution: Some(&attribution),
                        stream_observer: None,
                        provider_retry_attempts: None,
                    },
                    ProviderPromptLifecycle::none(),
                )
                .await
                .map(|result| result.text)
                .map_err(GatewayApplicationError::internal_from)
        })
    }
}

fn parse_effort(value: &str) -> Result<ReasoningEffort, GatewayApplicationError> {
    match value {
        "default" => Ok(ReasoningEffort::Default),
        "none" => Ok(ReasoningEffort::None),
        "minimal" => Ok(ReasoningEffort::Minimal),
        "low" => Ok(ReasoningEffort::Low),
        "medium" => Ok(ReasoningEffort::Medium),
        "high" => Ok(ReasoningEffort::High),
        "xhigh" => Ok(ReasoningEffort::Xhigh),
        "max" => Ok(ReasoningEffort::Max),
        _ => Err(GatewayApplicationError::internal()),
    }
}
