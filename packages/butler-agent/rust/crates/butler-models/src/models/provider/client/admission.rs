//! Physical context admission prepared from the actual round wire body.
use super::*;
use serde_json::Value;

impl ModelProvider {
    pub(super) async fn check_loaded_size(
        &self,
        config: &crate::models::ProviderRequestConfig,
        api: &str,
        admission: &request_admission::PreparedRequestAdmission<'_>,
        request: &ModelRoundRequest<'_>,
        response: Result<Value, ModelRoundError>,
    ) -> Result<Value, ModelRoundError> {
        // Tool-free rounds (titles, summaries) are much smaller, so a size that fits them says nothing about turns.
        if request.tools.is_empty() {
            return response;
        }
        let provider = &config.metadata.provider_id;
        if provider != "local" || config.metadata.context_window_tokens.is_some() {
            return response;
        }
        if let Err(error) = &response
            && !matches!(error, ModelRoundError::Provider(error) if error.code == "provider_context_limit_exceeded")
        {
            return response;
        }
        let Ok(receipt) = admission.admit() else {
            return response;
        };
        let needed = receipt.plan.compiled_input_tokens + receipt.plan.requested_output_tokens;
        // A server may silently cut a request that is too long and still answer.
        let fits = tokio::select! {
            biased;
            () = request.cancellation.cancelled() => return response,
            fits = self.config.learn_local_size(&config.metadata.model_ref, needed) => fits,
        };
        if !fits && response.is_ok() {
            return Err(ModelRoundError::Provider(Box::new(diagnostics::protocol(
                provider,
                api,
                "provider_context_limit_exceeded",
            ))));
        }
        response
    }

    pub(super) fn admission<'a>(
        &'a self,
        request: &ModelRoundRequest<'_>,
        config: &'a crate::models::ProviderRequestConfig,
        body: &serde_json::Value,
        serialized: Bytes,
        carrier: serialize::Carrier,
    ) -> Result<request_admission::PreparedRequestAdmission<'a>, ModelRoundError> {
        let codex_output = config
            .auth
            .mode()
            .is_chatgpt()
            .then_some(request.max_output_tokens)
            .flatten();
        request_admission::PreparedRequestAdmission::new(
            &request_admission::PrepareAdmissionInput {
                catalog: &self.catalog,
                config: self.config.as_ref(),
                provider: &config.metadata.provider_id,
                model_ref: &config.metadata.model_ref,
                butler_data: None,
                requested_output_tokens: serialize::requested_output_tokens(
                    body,
                    carrier,
                    codex_output,
                ),
                context_window_tokens: (config.metadata.provider_id == "local")
                    .then_some(config.metadata.context_window_tokens)
                    .flatten(),
                max_output_tokens: (config.metadata.provider_id == "local")
                    .then_some(config.metadata.max_output_tokens)
                    .flatten(),
                body,
                serialized,
            },
        )
    }
}
