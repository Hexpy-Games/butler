use std::{future::Future, pin::Pin, sync::Arc, time::Duration};

use tokio_util::sync::CancellationToken;
use url::Url;

use butler_turn::btcc::ProviderRequestError;

use super::super::{HostedApiShape, ModelProviderMetadata, ReasoningEffort};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProviderAuthMode {
    None,
    ApiKey,
    ChatGptPlan,
    ChatGptCodex,
}

impl ProviderAuthMode {
    /// Either ChatGPT sign-in: billed to the plan, stateless Responses.
    pub(crate) fn is_chatgpt(self) -> bool {
        matches!(self, Self::ChatGptPlan | Self::ChatGptCodex)
    }
}

/// Request-local credential lease. It is neither serializable nor debuggable;
/// an API key is wiped from memory when the lease is dropped.
pub enum ProviderAuth {
    None,
    /// A Custom model whose saved key, if it has one, cannot be read now.
    /// No credential is sent.
    LocalKeyLocked,
    ApiKey(zeroize::Zeroizing<String>),
    ChatGptPlan {
        authorization: zeroize::Zeroizing<String>,
        registration: String,
    },
    ChatGptCodex {
        authorization: zeroize::Zeroizing<String>,
        account_id: String,
        user_agent: String,
        registration: String,
    },
}

impl ProviderAuth {
    pub(crate) fn mode(&self) -> ProviderAuthMode {
        match self {
            Self::None | Self::LocalKeyLocked => ProviderAuthMode::None,
            Self::ApiKey(_) => ProviderAuthMode::ApiKey,
            Self::ChatGptPlan { .. } => ProviderAuthMode::ChatGptPlan,
            Self::ChatGptCodex { .. } => ProviderAuthMode::ChatGptCodex,
        }
    }

    pub(crate) fn explain_refusal(&self, error: &mut ProviderRequestError) {
        // The server asked for a key that may be saved but cannot be read.
        if matches!(self, Self::LocalKeyLocked) && matches!(error.status_code, Some(401 | 403)) {
            error.code = "credential_vault_unavailable".into();
            error.message = "The saved API key could not be read from the credential store.".into();
            error.retryable = false;
        }
    }

    /// The authorization and registration of either ChatGPT sign-in.
    pub(crate) fn chatgpt(&self) -> Option<(&zeroize::Zeroizing<String>, &str)> {
        match self {
            Self::ChatGptPlan {
                authorization,
                registration,
            }
            | Self::ChatGptCodex {
                authorization,
                registration,
                ..
            } => Some((authorization, registration)),
            Self::None | Self::LocalKeyLocked | Self::ApiKey(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ProviderRoundPolicy {
    pub total: Duration,
    pub idle: Option<Duration>,
    pub retry_base_ms: f64,
}

pub struct ProviderConfigRequest<'a> {
    pub model_ref: &'a str,
    pub rejected_authorization: Option<&'a str>,
    pub butler_data: Option<&'a str>,
}

/// One coherent, owned physical-request snapshot.
pub struct ProviderRequestConfig {
    pub metadata: ModelProviderMetadata,
    pub wire_model: String,
    pub endpoint: Url,
    pub api_shape: Option<HostedApiShape>,
    pub auth: ProviderAuth,
    pub policy: ProviderRoundPolicy,
    pub retry_attempts: f64,
    pub prompt_cache: ProviderPromptCachePolicy,
    /// OpenAI's request-local configured fallback; explicit request effort wins.
    pub prompt_reasoning_effort: Option<ReasoningEffort>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PromptCacheRetention {
    InMemory,
    Hours24,
}

#[derive(Default)]
pub struct ProviderPromptCachePolicy {
    pub key_prefix: Option<String>,
    pub retention: Option<PromptCacheRetention>,
}

pub type ProviderConfigFuture<'a> = Pin<
    Box<dyn Future<Output = Result<ProviderRequestConfig, Box<ProviderRequestError>>> + Send + 'a>,
>;

pub trait ProviderRequestConfigPort: Send + Sync {
    /// Source prompt routing reads the process-default config synchronously
    /// before invocation intent and before physical auth/config resolution.
    fn effective_prompt_model(
        &self,
        requested: Option<&str>,
    ) -> Result<String, butler_turn::btcc::ModelRoundError>;

    fn resolve<'a>(&'a self, request: ProviderConfigRequest<'a>) -> ProviderConfigFuture<'a>;

    /// Asks a Custom model's server for the loaded context size when none is
    /// saved and saves it. Returns false when the stated size cannot hold
    /// `needed` tokens.
    fn learn_local_size<'a>(
        &'a self,
        _model_ref: &'a str,
        _needed: f64,
    ) -> Pin<Box<dyn Future<Output = bool> + Send + 'a>> {
        Box::pin(std::future::ready(true))
    }

    /// Source sizing is synchronous and rereads the selected Butler data root.
    /// The returned snapshot is held only by the resulting measure closure.
    fn sizing_snapshot(
        &self,
        butler_data: Option<&str>,
    ) -> Result<Arc<super::super::ModelCatalogSnapshot>, butler_turn::btcc::ModelRoundError>;
}

pub type ProviderVisualCapabilityFuture<'a> =
    Pin<Box<dyn Future<Output = Result<String, ()>> + Send + 'a>>;

/// Host-owned live capability facts needed to revalidate an admitted visual
/// route immediately before a physical provider request.
pub trait ProviderVisualCapabilityPort: Send + Sync {
    fn zai_vision_tool_capability_digest<'a>(
        &'a self,
        metadata: &'a ModelProviderMetadata,
        cancellation: &'a CancellationToken,
    ) -> ProviderVisualCapabilityFuture<'a>;
}

pub trait ProviderClock: Send + Sync {
    fn now_epoch_millis(&self) -> i64;
}

pub struct ProviderObservation {
    pub request_bytes: usize,
}

pub trait ProviderObservationSink: Send + Sync {
    fn request(&self, observation: ProviderObservation);
    fn response(&self, provider: &str, model_ref: &str);
    fn failure(&self, error: &ProviderRequestError);
}
