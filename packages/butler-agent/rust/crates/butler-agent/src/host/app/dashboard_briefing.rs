//! App project briefing model calls through the existing process Models owner.

use std::{collections::HashSet, sync::Arc};

use tokio_util::sync::CancellationToken;

use butler_gateway::gateway::{
    AppProjectDashboardBriefingPort, AppProjectDashboardBriefingPrompt, ApplicationFuture,
    BriefingSpecialDay, GatewayApplicationError,
};
use butler_models::models::{
    ModelCatalog, ModelConfiguration, ModelProvider, PromptUsageAttribution,
    ProviderPromptLifecycle, ProviderPromptPort, ProviderPromptRequest, ReasoningEffort,
    TokenEstimateInput,
};
use butler_turn::conversation::AgentConversationStore;

pub(crate) struct AppDashboardBriefing {
    catalog: Arc<ModelCatalog>,
    configuration: Arc<ModelConfiguration>,
    provider: Arc<ModelProvider>,
    data_root: String,
    recall: Arc<butler_memory::cognition::MemoryRecall>,
    conversations: Arc<AgentConversationStore>,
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
            recall: runtime.memory_reads.recall.clone(),
            conversations: runtime.conversations.clone(),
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

    fn weather(&self, lat: f64, lon: f64) -> ApplicationFuture<Option<serde_json::Value>> {
        Box::pin(async move {
            let fetch = async {
                const MAX_BYTES: usize = 1024 * 1024;
                let source = std::env::var("BUTLER_WEATHER_URL").unwrap_or_default();
                let url = match source.trim() {
                    "off" => return None,
                    "" => "https://api.met.no/weatherapi/locationforecast/2.0/complete",
                    url => url,
                };
                let client = butler_log::http::external(butler_log::http::Purpose::new("weather"))
                    .redirect(butler_log::http::RedirectPolicy::none())
                    .user_agent(format!(
                        "Butler/{} https://butler-agent.com",
                        crate::host::build_info::current().version
                    ))
                    .build()
                    .ok()?;
                let mut response = client
                    .get(url)
                    .query(&[("lat", format!("{lat:.2}")), ("lon", format!("{lon:.2}"))])
                    .phase(butler_log::http::Phase::new("weather", 0).sensitive())
                    .send()
                    .await
                    .ok()?;
                if !response.status().is_success() {
                    return None;
                }
                let mut bytes = Vec::new();
                while let Some(chunk) = response.chunk().await.ok()? {
                    if chunk.len() > MAX_BYTES - bytes.len() {
                        return None;
                    }
                    bytes.extend_from_slice(&chunk);
                }
                serde_json::from_slice(&bytes).ok()
            };
            Ok(
                tokio::time::timeout(std::time::Duration::from_secs(5), fetch)
                    .await
                    .ok()
                    .flatten(),
            )
        })
    }

    fn special_days(
        &self,
        date: chrono::NaiveDate,
        language: String,
    ) -> ApplicationFuture<Vec<BriefingSpecialDay>> {
        let recall = self.recall.clone();
        let conversations = self.conversations.clone();
        Box::pin(async move {
            let cue = if language.starts_with("ko") {
                format!(
                    "{} 생일, 기념일, 사용자에게 중요한 날",
                    date.format("%-m월 %-d일")
                )
            } else {
                format!(
                    "Birthdays, anniversaries, and days that matter to the user on {}",
                    date.format("%B %-d")
                )
            };
            let results = recall
                .recall_without_judge(cue, 20)
                .await
                .unwrap_or_default();
            let mut candidates: Vec<BriefingSpecialDay> = Vec::new();
            let mut seen = HashSet::new();
            for (excerpt, message_id) in results {
                let Ok(message) = conversations.read_message_by_id(&message_id).await else {
                    return Ok(Vec::new());
                };
                if let Some(turn_id) = message.and_then(|message| message.message.turn_id)
                    && seen.insert((turn_id.clone(), excerpt.clone()))
                {
                    if let Some(candidate) =
                        candidates.iter_mut().find(|item| item.turn_id == turn_id)
                    {
                        candidate.excerpt.push('\n');
                        candidate.excerpt.push_str(&excerpt);
                    } else {
                        candidates.push(BriefingSpecialDay { excerpt, turn_id });
                    }
                }
            }
            Ok(candidates)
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
