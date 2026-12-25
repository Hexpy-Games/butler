//! Background rounds answered by an external program.

use std::sync::Arc;

use butler_turn::btcc::{
    ModelRoundError, ModelRoundPort, ModelRoundRequest, ModelRoundResult, OneShotError,
    OneShotRequest, OneShotRunner,
};
use serde_json::json;

use super::client::{ModelProvider, round_index};
use super::{result, round_usage, serialize};
use crate::models::{UsageAuthMode, parse_model_ref};

impl ModelProvider {
    /// Lets `runner` answer the background rounds of models an external program runs.
    #[must_use]
    pub fn with_one_shot(mut self, runner: Arc<OneShotRunner>) -> Self {
        self.one_shot = Some(runner);
        self
    }

    /// Stops external programs that still answer a background round.
    pub async fn close(&self) {
        if let Some(runner) = &self.one_shot {
            runner.close().await;
        }
    }

    /// One background round. A model that an external program answers runs that program once; it gets text only, so a round with tools or attachments is refused as any other round of such a model.
    pub async fn run_background(
        &self,
        request: ModelRoundRequest<'_>,
    ) -> Result<ModelRoundResult, ModelRoundError> {
        let provider = parse_model_ref(request.model).provider_id;
        let text_only = request.tools.is_empty()
            && request.attachments.is_empty()
            && request.image_manifests.is_empty();
        match self
            .one_shot
            .as_ref()
            .filter(|runner| text_only && runner.answers(&provider))
        {
            Some(runner) => self.run_one_shot(runner, &provider, request).await,
            None => self.run_round(request).await,
        }
    }

    async fn run_one_shot(
        &self,
        runner: &OneShotRunner,
        provider: &str,
        request: ModelRoundRequest<'_>,
    ) -> Result<ModelRoundResult, ModelRoundError> {
        let input = request
            .messages
            .iter()
            .map(|message| message.content.as_ref())
            .collect::<Vec<_>>()
            .join("\n\n");
        let question = OneShotRequest {
            model: request.model.to_owned(),
            effort: request.reasoning_effort.clone(),
            instructions: request.instructions.unwrap_or_default().to_owned(),
            input,
        };
        let answer = runner
            .run(provider, question, &request.cancellation)
            .await
            .map_err(|error| match error {
                OneShotError::Cancelled => ModelRoundError::Cancelled,
                error => {
                    tracing::warn!(provider, %error, "External program did not answer");
                    ModelRoundError::InvocationFailure {
                        code: None,
                        message: error.to_string(),
                    }
                }
            })?;
        let response = json!({"content":[{"type":"text","text":answer.text}],"stop_reason":"end_turn","usage":answer.usage});
        let result = result::decode(
            response,
            provider,
            request.model,
            serialize::Carrier::Anthropic,
            round_index(&request),
            &request,
            None,
        );
        round_usage::append(
            self,
            &request,
            result.usage.as_ref(),
            UsageAuthMode::Subscription,
            None,
            None,
        )?;
        Ok(result)
    }
}
